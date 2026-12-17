//! Real-time DSP rendering, sidechain ingestion, and built-in stereo test synth generator.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use super::backend::{
    AudioBackendError, DEFAULT_PREVIEW_SAMPLE_RATE, RunningStream, ThreadStreamGuard,
};
use crate::bridge::{SharedAudioBridge, UiNoteEvent};
use crate::sampler::SamplerEngine;

const TEST_SYNTH_BLOCK_FRAMES: usize = 256;

/// Renders interleaved floating-point output frames from the shared bridge and sampler engine.
pub(super) fn render_interleaved_f32(
    bridge: &SharedAudioBridge,
    engine: &mut SamplerEngine,
    local_rev: &mut u64,
    out: &mut [f32],
    channels: usize,
) {
    if channels == 0 || out.is_empty() {
        return;
    }

    bridge.try_sync_audio(local_rev, engine);
    while let Some(ev) = bridge.pop_note_event() {
        match ev {
            UiNoteEvent::NoteOn { pitch, velocity } => {
                engine.note_on(0, pitch, velocity, 0.0, -1);
            }
            UiNoteEvent::NoteOff { pitch } => {
                engine.note_off(0, pitch, -1);
            }
            UiNoteEvent::PadOn { pad_idx, velocity } => {
                engine.trigger_pad_direct(pad_idx, velocity);
            }
            UiNoteEvent::PadOff { pad_idx } => {
                engine.release_pad_direct(pad_idx);
            }
            UiNoteEvent::AllNotesOff => {
                engine.reset();
            }
        }
    }

    let gain = bridge.gain();
    for frame in out.chunks_exact_mut(channels) {
        let (l, r) = engine.next_frame(gain);
        if channels == 1 {
            frame[0] = (0.5 * (l + r)) as f32;
        } else {
            frame[0] = l as f32;
            frame[1] = r as f32;
            for extra in frame.iter_mut().skip(2) {
                *extra = 0.0;
            }
        }
    }
}

/// Feeds interleaved input frames into the bridge peak detector and capture ring when recording.
pub(super) fn ingest_interleaved_f32(
    bridge: &SharedAudioBridge,
    input: &[f32],
    channels: usize,
) -> f32 {
    if channels == 0 || input.is_empty() {
        bridge.update_input_peak(0.0);
        return 0.0;
    }

    let recording = bridge.is_recording();
    let mut peak = 0.0_f32;
    for frame in input.chunks_exact(channels) {
        let sl = frame[0];
        let sr = if channels >= 2 { frame[1] } else { sl };
        peak = peak.max(sl.abs()).max(sr.abs());
        if recording {
            bridge.push_capture_frame(sl, sr);
        }
    }
    bridge.update_input_peak(peak);
    peak
}

/// Stereo musical synth generator used as a built-in sidechain test source.
pub(super) struct TestSynthGenerator {
    sample_rate: f64,
    frame_index: u64,
    phase_l: f64,
    phase_r: f64,
}

impl TestSynthGenerator {
    #[must_use]
    pub(super) fn new(sample_rate_hz: u32) -> Self {
        Self {
            sample_rate: f64::from(sample_rate_hz.max(1)),
            frame_index: 0,
            phase_l: 0.0,
            phase_r: 0.0,
        }
    }

    pub(super) fn fill_stereo(&mut self, out: &mut [f32]) {
        const STEP_FREQS_HZ: [f64; 8] = [
            261.63, // C4
            311.13, // Eb4
            392.00, // G4
            466.16, // Bb4
            523.25, // C5
            466.16, // Bb4
            392.00, // G4
            293.66, // D4
        ];
        const STEP_SECS: f64 = 0.25;
        let step_frames = ((self.sample_rate * STEP_SECS).round() as u64).max(1);
        let tau = std::f64::consts::TAU;

        for frame in out.as_chunks_mut::<2>().0 {
            let step_rem = (self.frame_index / step_frames) % (STEP_FREQS_HZ.len() as u64);
            let step_idx = usize::try_from(step_rem).unwrap_or(0);
            let pos_in_step = (self.frame_index % step_frames) as f64 / self.sample_rate;
            let freq = STEP_FREQS_HZ[step_idx];

            let attack = (pos_in_step / 0.008).min(1.0);
            let decay = (-pos_in_step * 9.5).exp();
            let env = attack * decay * 0.48;

            self.phase_l = (self.phase_l + freq / self.sample_rate).fract();
            self.phase_r = (self.phase_r + (freq * 1.003) / self.sample_rate).fract();

            let sl = ((tau * self.phase_l).sin()
                + 0.35 * (tau * 2.0 * self.phase_l).sin()
                + 0.12 * (tau * 3.0 * self.phase_l).sin())
                * env;
            let sr = ((tau * self.phase_r).sin()
                + 0.35 * (tau * 2.0 * self.phase_r).sin()
                + 0.12 * (tau * 3.0 * self.phase_r).sin())
                * env;

            frame[0] = (sl as f32).clamp(-1.0, 1.0);
            frame[1] = (sr as f32).clamp(-1.0, 1.0);
            self.frame_index = self.frame_index.wrapping_add(1);
        }
    }
}

pub(super) fn start_test_synth_stream(
    bridge: Arc<SharedAudioBridge>,
) -> Result<RunningStream, AudioBackendError> {
    let sr = DEFAULT_PREVIEW_SAMPLE_RATE;
    let guard = ThreadStreamGuard::spawn("sampler-test-synth", move |stop| {
        let mut synth = TestSynthGenerator::new(sr);
        let mut buf = vec![0.0_f32; TEST_SYNTH_BLOCK_FRAMES * 2];
        let block_dur = Duration::from_secs_f64(TEST_SYNTH_BLOCK_FRAMES as f64 / f64::from(sr));
        let mut next_tick = Instant::now();

        while !stop.load(Ordering::Acquire) {
            synth.fill_stereo(&mut buf);
            let _ = ingest_interleaved_f32(&bridge, &buf, 2);

            next_tick += block_dur;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }
    })?;
    Ok(RunningStream::new(sr, guard))
}
