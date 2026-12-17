use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::backend::{
    AudioBackend, AudioBackendError, AudioDeviceInfo, DEFAULT_PREVIEW_SAMPLE_RATE, RunningStream,
    ThreadStreamGuard,
};
use super::dsp::{TestSynthGenerator, ingest_interleaved_f32, render_interleaved_f32};
use super::host::PreviewAudioHost;
use crate::bridge::SharedAudioBridge;
use crate::sampler::SamplerEngine;

#[test]
fn render_interleaved_outputs_triggered_pad_audio_and_silences_on_all_notes_off() {
    let bridge = SharedAudioBridge::new();
    let mut engine = SamplerEngine::new(44_100.0);
    let mut local_rev = 0;

    bridge.push_pad_on(0, 0.9);
    let mut stereo = vec![0.0_f32; 256 * 2];
    render_interleaved_f32(&bridge, &mut engine, &mut local_rev, &mut stereo, 2);

    let peak = stereo.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(peak > 1e-3, "expected audible pad output, got peak {peak}");

    bridge.push_all_notes_off();
    stereo.fill(1.0);
    render_interleaved_f32(&bridge, &mut engine, &mut local_rev, &mut stereo, 2);
    let silent_peak = stereo.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(
        silent_peak < 1e-6,
        "expected silence after AllNotesOff, got peak {silent_peak}"
    );
}

#[test]
fn ingest_interleaved_captures_only_while_recording_and_reports_peak() {
    let bridge = SharedAudioBridge::new();
    let input = [0.25_f32, -0.5, 0.75, -0.25];

    // Not recording: updates peak without writing frames into capture ring.
    let peak_idle = ingest_interleaved_f32(&bridge, &input, 2);
    assert!((peak_idle - 0.75).abs() < 1e-6);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    bridge.drain_captured_frames(&mut l, &mut r, 64);
    assert!(l.is_empty());

    // Recording stereo: pushes exact left/right samples.
    bridge.start_recording();
    let peak_rec = ingest_interleaved_f32(&bridge, &input, 2);
    assert!((peak_rec - 0.75).abs() < 1e-6);
    bridge.drain_captured_frames(&mut l, &mut r, 64);
    assert_eq!(l, vec![0.25, 0.75]);
    assert_eq!(r, vec![-0.5, -0.25]);

    // Recording mono: duplicates channel 0 into left and right.
    l.clear();
    r.clear();
    let mono = [0.4_f32, -0.2];
    let peak_mono = ingest_interleaved_f32(&bridge, &mono, 1);
    assert!((peak_mono - 0.4).abs() < 1e-6);
    bridge.drain_captured_frames(&mut l, &mut r, 64);
    assert_eq!(l, vec![0.4, -0.2]);
    assert_eq!(r, vec![0.4, -0.2]);
}

#[test]
fn test_synth_generator_produces_bounded_audible_stereo_audio() {
    let mut synth = TestSynthGenerator::new(44_100);
    let mut buf = vec![0.0_f32; 4096 * 2];
    synth.fill_stereo(&mut buf);

    assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    let peak = buf.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(peak > 0.15, "expected audible test synth peak, got {peak}");

    // Stereo width: left and right channels should differ over a phrase.
    let stereo_diff = buf
        .as_chunks::<2>()
        .0
        .iter()
        .map(|ch| (ch[0] - ch[1]).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        stereo_diff > 1e-3,
        "expected stereo spread in test synth, got max diff {stereo_diff}"
    );
}

#[derive(Clone, Default)]
struct FakeBackend {
    outputs: Arc<Mutex<Vec<AudioDeviceInfo>>>,
    inputs: Arc<Mutex<Vec<AudioDeviceInfo>>>,
    opened_outputs: Arc<Mutex<Vec<Option<String>>>>,
    opened_inputs: Arc<Mutex<Vec<Option<String>>>>,
    fail_output_id: Option<String>,
    fail_input_id: Option<String>,
    output_sr: u32,
    input_sr: u32,
}

impl FakeBackend {
    fn sample() -> Self {
        Self {
            outputs: Arc::new(Mutex::new(vec![AudioDeviceInfo {
                id: "sink.main".into(),
                name: "Studio Monitors".into(),
                detail: "48.0 kHz".into(),
                sample_rate_hz: Some(48_000),
            }])),
            inputs: Arc::new(Mutex::new(vec![AudioDeviceInfo {
                id: "src.mic".into(),
                name: "USB Mic".into(),
                detail: "44.1 kHz".into(),
                sample_rate_hz: Some(44_100),
            }])),
            opened_outputs: Arc::new(Mutex::new(Vec::new())),
            opened_inputs: Arc::new(Mutex::new(Vec::new())),
            fail_output_id: None,
            fail_input_id: None,
            output_sr: 48_000,
            input_sr: 44_100,
        }
    }
}

impl AudioBackend for FakeBackend {
    fn list_outputs(&self) -> Vec<AudioDeviceInfo> {
        self.outputs.lock().unwrap().clone()
    }

    fn list_inputs(&self) -> Vec<AudioDeviceInfo> {
        self.inputs.lock().unwrap().clone()
    }

    fn start_output(
        &self,
        device_id: Option<&str>,
        _bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        if self.fail_output_id.as_deref() == device_id && device_id.is_some() {
            return Err(AudioBackendError::OpenFailed("device busy".into()));
        }
        self.opened_outputs
            .lock()
            .unwrap()
            .push(device_id.map(str::to_owned));
        Ok(RunningStream::new(self.output_sr, ()))
    }

    fn start_input(
        &self,
        device_id: Option<&str>,
        _bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        if self.fail_input_id.as_deref() == device_id && device_id.is_some() {
            return Err(AudioBackendError::Unavailable("mic denied".into()));
        }
        self.opened_inputs
            .lock()
            .unwrap()
            .push(device_id.map(str::to_owned));
        Ok(RunningStream::new(self.input_sr, ()))
    }
}

#[test]
fn host_manages_output_and_sidechain_selection_and_updates_bridge_diagnostics() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let backend = FakeBackend::sample();
    let opened_outputs = Arc::clone(&backend.opened_outputs);
    let opened_inputs = Arc::clone(&backend.opened_inputs);
    let mut host = PreviewAudioHost::new(Arc::clone(&bridge), backend);

    // Initial state: off, sidechain inactive.
    assert!(!host.is_output_active());
    assert!(!host.is_sidechain_active());
    assert_eq!(bridge.input_diag().2 & (1 << 1), 0);

    // Output list: [Off, System Default, Studio Monitors]
    let outs = host.output_options();
    assert_eq!(outs.len(), 3);
    assert_eq!(outs[0].name, "Off (Mute)");
    assert!(outs[0].active);
    assert_eq!(outs[1].name, "System Default");
    assert_eq!(outs[2].name, "Studio Monitors");

    // Start default output -> opens None device id and updates sample rate.
    host.start_default_output();
    assert!(host.is_output_active());
    assert_eq!(host.sample_rate_label(), "48.0 kHz");
    assert_eq!(*opened_outputs.lock().unwrap(), vec![None]);

    // Select specific output device.
    host.select_output_index(2);
    assert!(host.output_options()[2].active);
    assert_eq!(
        *opened_outputs.lock().unwrap(),
        vec![None, Some("sink.main".into())]
    );

    // Input list: [Off, Test Synth, System Default, USB Mic]
    let ins = host.input_options();
    assert_eq!(ins.len(), 4);
    assert_eq!(ins[0].name, "Off");
    assert_eq!(ins[1].name, "Test Synth");
    assert_eq!(ins[2].name, "System Default");
    assert_eq!(ins[3].name, "USB Mic");

    // Select OS sidechain input -> sets sidechain LED active and stamps capture sample rate.
    host.select_input_index(3);
    assert!(host.is_sidechain_active());
    assert_ne!(bridge.input_diag().2 & (1 << 1), 0);
    assert_eq!(bridge.sample_rate(), 44_100);
    assert_eq!(*opened_inputs.lock().unwrap(), vec![Some("src.mic".into())]);

    // Turning sidechain off clears sidechain LED and restores output sample rate.
    host.select_input_index(0);
    assert!(!host.is_sidechain_active());
    assert_eq!(bridge.input_diag().2 & (1 << 1), 0);
    assert_eq!(bridge.sample_rate(), 48_000);
}

#[test]
fn host_test_synth_sidechain_feeds_real_frames_into_bridge_capture_ring() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut host = PreviewAudioHost::new(Arc::clone(&bridge), FakeBackend::sample());

    host.select_input_index(1); // Test Synth
    assert!(host.is_sidechain_active());
    assert_ne!(bridge.input_diag().2 & (1 << 1), 0);
    assert_eq!(bridge.sample_rate(), DEFAULT_PREVIEW_SAMPLE_RATE);

    bridge.start_recording();
    let mut left = Vec::new();
    let mut right = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(500);
    while left.len() < 256 && Instant::now() < deadline {
        bridge.drain_captured_frames(&mut left, &mut right, 4096);
        thread::sleep(Duration::from_millis(5));
    }
    bridge.stop_recording();

    assert!(
        left.len() >= 256,
        "expected >= 256 frames from test synth, got {}",
        left.len()
    );
    let peak = left
        .iter()
        .chain(right.iter())
        .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    assert!(
        peak > 0.05,
        "expected audible test synth capture, got {peak}"
    );
}

#[test]
fn host_handles_open_failure_gracefully_and_preserves_selection_on_refresh() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut backend = FakeBackend::sample();
    backend.fail_output_id = Some("sink.main".into());
    let inputs_handle = Arc::clone(&backend.inputs);
    let mut host = PreviewAudioHost::new(Arc::clone(&bridge), backend);

    host.select_output_index(2); // fails with "device busy"
    assert!(!host.is_output_active());
    assert!(host.output_options()[0].active);
    assert!(host.status_text().contains("device busy"));

    // Refresh picks up newly plugged devices while keeping active selection.
    host.select_input_index(3); // USB Mic
    inputs_handle.lock().unwrap().push(AudioDeviceInfo {
        id: "src.loop".into(),
        name: "Loopback".into(),
        detail: "48.0 kHz".into(),
        sample_rate_hz: Some(48_000),
    });
    host.refresh_devices();
    let ins = host.input_options();
    assert_eq!(ins.len(), 5);
    assert!(ins[3].active, "USB Mic should remain active after refresh");
    assert_eq!(ins[4].name, "Loopback");
}

#[test]
fn detached_stream_guard_signals_stop_without_blocking_caller() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let started = Instant::now();
    {
        let _guard = ThreadStreamGuard::spawn_detached("test-detached", move |stop| {
            let _ = rx.recv_timeout(Duration::from_millis(200));
            assert!(stop.load(Ordering::Acquire));
        })
        .expect("spawn detached guard");
    }
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "detached guard drop should not block waiting for worker"
    );
    let _ = tx.send(());
}
