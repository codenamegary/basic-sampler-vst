//! Lock-free bridge shared between the audio processor, VST3 state stream, and UI.

#![cfg_attr(
    not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
    expect(
        dead_code,
        reason = "UI-side methods are called by native window backends (win32/x11/macos)"
    )
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::sampler::{
    BuiltInSample, DecodedState, LoadedPreset, NUM_PADS, PadConfig, PadState, PresetError,
    PresetLibrary, PresetSummary, SamplerEngine, create_default_drumkit_pads, decode_state,
    default_preset_dir, encode_state_with_preset, pads_match_baseline, sanitize_pad_name,
};
use crate::wav::{SampleBuffer, WavError, load_wav_file};

pub(crate) const DEFAULT_GAIN: f64 = 0.8;

const RING_CAPACITY: usize = 64;
const RING_MASK: usize = RING_CAPACITY - 1;

const CAPTURE_CAPACITY: usize = 65_536;
const CAPTURE_MASK: usize = CAPTURE_CAPACITY - 1;

const KIND_NOTE_OFF: u32 = 0;
const KIND_NOTE_ON: u32 = 1;
const KIND_PAD_OFF: u32 = 2;
const KIND_PAD_ON: u32 = 3;
const KIND_ALL_NOTES_OFF: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum UiNoteEvent {
    NoteOn { pitch: i16, velocity: f32 },
    NoteOff { pitch: i16 },
    PadOn { pad_idx: usize, velocity: f32 },
    PadOff { pad_idx: usize },
    AllNotesOff,
}

/// Snapshot of preset library and dirty status exposed to the UI layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresetUiSnapshot {
    pub(crate) summaries: Vec<PresetSummary>,
    pub(crate) active_index: usize,
    pub(crate) active_name: String,
    pub(crate) is_factory: bool,
    pub(crate) is_modified: bool,
}

struct PresetRuntime {
    library: PresetLibrary,
    baseline_pads: Box<[PadState; NUM_PADS]>,
}

/// Bridge shared between the audio processor, VST3 state stream, and native UI view.
pub(crate) struct SharedAudioBridge {
    master_gain_bits: AtomicU64,
    pad_revision: AtomicU64,
    sample_rate_hz: AtomicU32,
    recording_active: AtomicBool,
    input_peak_bits: AtomicU32,
    diag_num_inputs: AtomicI32,
    diag_in_channels: AtomicI32,
    diag_in_active_mask: AtomicU32,
    diag_in_silence: AtomicU64,
    ring_head: AtomicUsize,
    ring_tail: AtomicUsize,
    ring_slots: [AtomicU32; RING_CAPACITY],
    capture_head: AtomicUsize,
    capture_tail: AtomicUsize,
    capture_left: Box<[AtomicU32]>,
    capture_right: Box<[AtomicU32]>,
    pads: Mutex<[PadState; NUM_PADS]>,
    presets: Mutex<PresetRuntime>,
    retired_buffers: Mutex<Vec<Arc<SampleBuffer>>>,
}

impl Default for SharedAudioBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedAudioBridge {
    #[must_use]
    pub(crate) fn new() -> Self {
        let preset_dir = if cfg!(test) {
            None
        } else {
            default_preset_dir()
        };
        Self::with_preset_dir(preset_dir)
    }

    #[must_use]
    pub(crate) fn with_preset_dir(preset_dir: Option<PathBuf>) -> Self {
        let pads = create_default_drumkit_pads();
        let baseline_pads = Box::new(pads.clone());
        let library = PresetLibrary::open(preset_dir);

        let capture_left = (0..CAPTURE_CAPACITY)
            .map(|_| AtomicU32::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let capture_right = (0..CAPTURE_CAPACITY)
            .map(|_| AtomicU32::new(0))
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Self {
            master_gain_bits: AtomicU64::new(DEFAULT_GAIN.to_bits()),
            pad_revision: AtomicU64::new(1),
            sample_rate_hz: AtomicU32::new(44_100),
            recording_active: AtomicBool::new(false),
            input_peak_bits: AtomicU32::new(0.0_f32.to_bits()),
            diag_num_inputs: AtomicI32::new(-1),
            diag_in_channels: AtomicI32::new(0),
            diag_in_active_mask: AtomicU32::new(0b11),
            diag_in_silence: AtomicU64::new(0),
            ring_head: AtomicUsize::new(0),
            ring_tail: AtomicUsize::new(0),
            ring_slots: std::array::from_fn(|_| AtomicU32::new(0)),
            capture_head: AtomicUsize::new(0),
            capture_tail: AtomicUsize::new(0),
            capture_left,
            capture_right,
            pads: Mutex::new(pads),
            presets: Mutex::new(PresetRuntime {
                library,
                baseline_pads,
            }),
            retired_buffers: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn set_sample_rate(&self, sr: f64) {
        if sr.is_finite() && sr > 1_000.0 && sr < 768_000.0 {
            self.sample_rate_hz
                .store(sr.round() as u32, Ordering::Relaxed);
        }
    }

    #[must_use]
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate_hz.load(Ordering::Relaxed).max(1)
    }

    #[must_use]
    pub(crate) fn is_recording(&self) -> bool {
        self.recording_active.load(Ordering::Acquire)
    }

    pub(crate) fn set_diag_input_active(&self, bus_idx: usize, active: bool) {
        if bus_idx < 32 {
            let bit = 1u32 << bus_idx;
            if active {
                self.diag_in_active_mask.fetch_or(bit, Ordering::Relaxed);
            } else {
                self.diag_in_active_mask.fetch_and(!bit, Ordering::Relaxed);
            }
        }
    }

    pub(crate) fn update_input_diag(&self, num_inputs: i32, in_channels: i32, silence_flags: u64) {
        self.diag_num_inputs.store(num_inputs, Ordering::Relaxed);
        self.diag_in_channels.store(in_channels, Ordering::Relaxed);
        self.diag_in_silence.store(silence_flags, Ordering::Relaxed);
    }

    #[must_use]
    pub(crate) fn input_diag(&self) -> (i32, i32, u32, u64) {
        (
            self.diag_num_inputs.load(Ordering::Relaxed),
            self.diag_in_channels.load(Ordering::Relaxed),
            self.diag_in_active_mask.load(Ordering::Relaxed),
            self.diag_in_silence.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn update_input_peak(&self, block_peak: f32) {
        let clamped = if block_peak.is_finite() {
            block_peak.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let prev = f32::from_bits(self.input_peak_bits.load(Ordering::Relaxed));
        let smoothed = clamped.max(prev * 0.82);
        self.input_peak_bits
            .store(smoothed.to_bits(), Ordering::Relaxed);
    }

    #[must_use]
    pub(crate) fn input_peak(&self) -> f32 {
        f32::from_bits(self.input_peak_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /// Pushes one stereo input frame from the real-time audio thread into the lock-free ring.
    #[inline]
    pub(crate) fn push_capture_frame(&self, left: f32, right: f32) {
        let tail = self.capture_tail.load(Ordering::Relaxed);
        let next = tail.wrapping_add(1);
        let head = self.capture_head.load(Ordering::Acquire);
        if next.wrapping_sub(head) > CAPTURE_CAPACITY {
            return;
        }
        let slot = tail & CAPTURE_MASK;
        self.capture_left[slot].store(left.to_bits(), Ordering::Relaxed);
        self.capture_right[slot].store(right.to_bits(), Ordering::Relaxed);
        self.capture_tail.store(next, Ordering::Release);
    }

    pub(crate) fn start_recording(&self) {
        let tail = self.capture_tail.load(Ordering::Acquire);
        self.capture_head.store(tail, Ordering::Release);
        self.recording_active.store(true, Ordering::Release);
    }

    pub(crate) fn stop_recording(&self) {
        self.recording_active.store(false, Ordering::Release);
    }

    pub(crate) fn drain_captured_frames(
        &self,
        out_left: &mut Vec<f32>,
        out_right: &mut Vec<f32>,
        max_frames: usize,
    ) {
        let mut head = self.capture_head.load(Ordering::Relaxed);
        let tail = self.capture_tail.load(Ordering::Acquire);
        while head != tail {
            let slot = head & CAPTURE_MASK;
            if out_left.len() < max_frames {
                out_left.push(f32::from_bits(
                    self.capture_left[slot].load(Ordering::Relaxed),
                ));
                out_right.push(f32::from_bits(
                    self.capture_right[slot].load(Ordering::Relaxed),
                ));
            }
            head = head.wrapping_add(1);
        }
        self.capture_head.store(head, Ordering::Release);
    }

    pub(crate) fn commit_recorded_pad(
        &self,
        idx: usize,
        sample_rate: u32,
        left: Vec<f32>,
        right: Vec<f32>,
    ) {
        if idx >= NUM_PADS || left.is_empty() {
            return;
        }
        let decoded = Arc::new(SampleBuffer::from_stereo(sample_rate, left, right));
        let old_buf = {
            let mut guard = match self.pads.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if guard[idx].built_in.is_some() || guard[idx].name == format!("Pad {}", idx + 1) {
                guard[idx].name = format!("Rec {}", idx + 1);
            }
            guard[idx].file_path = None;
            guard[idx].is_recorded = true;
            guard[idx].built_in = None;
            guard[idx].config.trim_start = 0.0;
            guard[idx].config.trim_end = 1.0;
            guard[idx].buffer.replace(decoded)
        };
        if let Some(old) = old_buf {
            self.retire_buffer(old);
        }
        self.pad_revision.fetch_add(1, Ordering::Release);
    }

    #[must_use]
    pub(crate) fn gain(&self) -> f64 {
        f64::from_bits(self.master_gain_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub(crate) fn set_gain(&self, value: f64) {
        let clamped = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            DEFAULT_GAIN
        };
        self.master_gain_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
    }

    /// Synchronizes pad configs and sample buffers into the audio engine without blocking.
    pub(crate) fn try_sync_audio(&self, local_rev: &mut u64, engine: &mut SamplerEngine) {
        let rev = self.pad_revision.load(Ordering::Acquire);
        if rev == *local_rev {
            return;
        }
        let Ok(guard) = self.pads.try_lock() else {
            return;
        };
        let mut configs = [PadConfig::default(); NUM_PADS];
        let mut buffers: [Option<Arc<SampleBuffer>>; NUM_PADS] = std::array::from_fn(|_| None);
        for i in 0..NUM_PADS {
            configs[i] = guard[i].config;
            buffers[i] = guard[i].buffer.as_ref().map(Arc::clone);
        }
        drop(guard);
        engine.sync_pads(&configs, &buffers);
        *local_rev = rev;
    }

    #[must_use]
    pub(crate) fn snapshot_pads(&self) -> [PadState; NUM_PADS] {
        match self.pads.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub(crate) fn update_pad_config(&self, idx: usize, f: impl FnOnce(&mut PadConfig)) {
        if idx >= NUM_PADS {
            return;
        }
        let mut guard = match self.pads.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard[idx].config);
        self.pad_revision.fetch_add(1, Ordering::Release);
    }

    #[must_use]
    pub(crate) fn rename_pad(&self, idx: usize, name: &str) -> Option<String> {
        if idx >= NUM_PADS {
            return None;
        }
        let cleaned = sanitize_pad_name(name)?;
        let mut guard = match self.pads.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard[idx].name.clone_from(&cleaned);
        Some(cleaned)
    }

    pub(crate) fn clear_pad(&self, idx: usize) {
        if idx >= NUM_PADS {
            return;
        }
        let old = {
            let mut guard = match self.pads.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let prev = guard[idx].buffer.take();
            guard[idx] = PadState::empty(idx);
            prev
        };
        if let Some(buf) = old {
            self.retire_buffer(buf);
        }
        self.pad_revision.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn clear_all_pads(&self) {
        let mut old_buffers = Vec::new();
        {
            let mut guard = match self.pads.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            for (idx, pad) in guard.iter_mut().enumerate() {
                if let Some(buf) = pad.buffer.take() {
                    old_buffers.push(buf);
                }
                *pad = PadState::empty(idx);
            }
        }
        for old in old_buffers {
            self.retire_buffer(old);
        }
        self.push_all_notes_off();
        self.pad_revision.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn load_pad_wav(&self, idx: usize, path: &str) -> Result<String, WavError> {
        if idx >= NUM_PADS {
            return Err(WavError::InvalidHeader);
        }
        let decoded = load_wav_file(Path::new(path))?;
        self.load_pad_buffer(idx, path, decoded)
    }

    pub(crate) fn load_pad_buffer(
        &self,
        idx: usize,
        path: &str,
        buffer: SampleBuffer,
    ) -> Result<String, WavError> {
        if idx >= NUM_PADS {
            return Err(WavError::InvalidHeader);
        }
        let decoded = Arc::new(buffer);
        let file_name = path
            .rsplit(['\\', '/'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(path);
        let stem: String = file_name
            .rsplit_once('.')
            .map_or(file_name, |(base, _)| base)
            .chars()
            .take(16)
            .collect();

        let old_buf = {
            let mut guard = match self.pads.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard[idx].name = stem;
            guard[idx].file_path = Some(path.to_string());
            guard[idx].is_recorded = false;
            guard[idx].built_in = None;
            guard[idx].config.trim_start = 0.0;
            guard[idx].config.trim_end = 1.0;
            guard[idx].buffer.replace(decoded)
        };
        if let Some(old) = old_buf {
            self.retire_buffer(old);
        }
        self.pad_revision.fetch_add(1, Ordering::Release);
        Ok(file_name.to_string())
    }

    fn retire_buffer(&self, buffer: Arc<SampleBuffer>) {
        if let Ok(mut retired) = self.retired_buffers.lock() {
            retired.retain(|b| Arc::strong_count(b) > 1);
            if Arc::strong_count(&buffer) > 1 {
                retired.push(buffer);
            }
        }
    }

    #[must_use]
    pub(crate) fn is_preset_modified(&self) -> bool {
        let pads = self.snapshot_pads();
        let runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        !pads_match_baseline(&pads, &runtime.baseline_pads)
    }

    #[must_use]
    pub(crate) fn preset_snapshot(&self) -> PresetUiSnapshot {
        let pads = self.snapshot_pads();
        let runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let is_modified = !pads_match_baseline(&pads, &runtime.baseline_pads);
        PresetUiSnapshot {
            summaries: runtime.library.summaries(),
            active_index: runtime.library.active_index(),
            active_name: runtime.library.active_name().to_owned(),
            is_factory: runtime.library.is_active_factory(),
            is_modified,
        }
    }

    #[must_use]
    pub(crate) fn default_preset_copy_name(&self) -> String {
        let runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        runtime.library.default_copy_name()
    }

    pub(crate) fn select_preset(&self, idx: usize) -> Result<String, PresetError> {
        let loaded = {
            let mut runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.library.select(idx)?
        };
        Ok(self.apply_loaded_preset(loaded, load_wav_file))
    }

    pub(crate) fn step_preset(&self, delta: i32) -> Result<String, PresetError> {
        let loaded = {
            let mut runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.library.step(delta)?
        };
        Ok(self.apply_loaded_preset(loaded, load_wav_file))
    }

    #[must_use]
    pub(crate) fn revert_preset(&self) -> String {
        let loaded = {
            let runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.library.active_payload()
        };
        self.apply_loaded_preset(loaded, load_wav_file)
    }

    pub(crate) fn save_preset(&self) -> Result<String, PresetError> {
        let pads = self.snapshot_pads();
        let gain = self.gain();
        let mut runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let name = runtime.library.save_active(gain, &pads)?;
        *runtime.baseline_pads = pads;
        Ok(name)
    }

    pub(crate) fn save_preset_as(&self, raw_name: &str) -> Result<String, PresetError> {
        let pads = self.snapshot_pads();
        let gain = self.gain();
        let mut runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let name = runtime.library.save_as(raw_name, gain, &pads)?;
        *runtime.baseline_pads = pads;
        Ok(name)
    }

    pub(crate) fn rename_preset(&self, idx: usize, raw_name: &str) -> Result<String, PresetError> {
        let mut runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        runtime.library.rename(idx, raw_name)
    }

    pub(crate) fn delete_preset(&self, idx: usize) -> Result<String, PresetError> {
        let (removed, fallback) = {
            let mut runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.library.delete(idx)?
        };
        if let Some(loaded) = fallback {
            let _ = self.apply_loaded_preset(loaded, load_wav_file);
        }
        Ok(removed)
    }

    fn apply_loaded_preset(
        &self,
        loaded: LoadedPreset,
        load_wav: impl Fn(&Path) -> Result<SampleBuffer, WavError>,
    ) -> String {
        let (name, new_pads) = match loaded {
            LoadedPreset::FactoryDefault { name, pads } => (name, *pads),
            LoadedPreset::UserState { name, state_bytes } => {
                if let Some(decoded) = decode_state(&state_bytes) {
                    self.set_gain(decoded.master_gain);
                    let pads = materialize_decoded_pads(decoded, load_wav);
                    (name, pads)
                } else {
                    (name, create_default_drumkit_pads())
                }
            }
        };

        let baseline = Box::new(new_pads.clone());
        self.install_pads(new_pads);
        self.push_all_notes_off();

        let mut runtime = match self.presets.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        runtime.baseline_pads = baseline;
        name
    }

    fn install_pads(&self, new_pads: [PadState; NUM_PADS]) {
        let mut old_buffers = Vec::new();
        {
            let mut guard = match self.pads.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            for pad in guard.iter_mut() {
                if let Some(b) = pad.buffer.take() {
                    old_buffers.push(b);
                }
            }
            *guard = new_pads;
        }
        for old in old_buffers {
            self.retire_buffer(old);
        }
        self.pad_revision.fetch_add(1, Ordering::Release);
    }

    #[must_use]
    pub(crate) fn serialize_state(&self) -> Vec<u8> {
        let pads = self.snapshot_pads();
        let active_preset = {
            let runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.library.active_name().to_owned()
        };
        encode_state_with_preset(self.gain(), &pads, Some(&active_preset))
    }

    pub(crate) fn restore_state(&self, bytes: &[u8]) {
        self.restore_state_with(bytes, load_wav_file);
    }

    pub(crate) fn restore_state_with(
        &self,
        bytes: &[u8],
        load_wav: impl Fn(&Path) -> Result<SampleBuffer, WavError>,
    ) {
        if let Some(decoded) = decode_state(bytes) {
            self.set_gain(decoded.master_gain);
            let active_preset_name = decoded.active_preset_name.clone();
            let new_pads = materialize_decoded_pads(decoded, &load_wav);
            self.install_pads(new_pads);

            let baseline_payload = {
                let mut runtime = match self.presets.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                if let Some(ref name) = active_preset_name {
                    runtime.library.set_active_by_name(name);
                } else {
                    runtime
                        .library
                        .set_active_by_name(crate::sampler::DEFAULT_PRESET_NAME);
                }
                runtime.library.active_payload()
            };

            let baseline_pads = match baseline_payload {
                LoadedPreset::FactoryDefault { pads, .. } => pads,
                LoadedPreset::UserState { state_bytes, .. } => {
                    if let Some(base_decoded) = decode_state(&state_bytes) {
                        Box::new(materialize_decoded_pads(base_decoded, &load_wav))
                    } else {
                        Box::new(create_default_drumkit_pads())
                    }
                }
            };
            let mut runtime = match self.presets.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            runtime.baseline_pads = baseline_pads;
        } else if bytes.len() == 8
            && let Ok(arr) = bytes.try_into()
        {
            self.set_gain(f64::from_le_bytes(arr));
        }
    }

    pub(crate) fn push_note_on(&self, pitch: i16, velocity: f32) {
        let p = u32::try_from(pitch.clamp(0, 127)).unwrap_or(48);
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round() as u32;
        self.push_raw((KIND_NOTE_ON << 16) | (p << 8) | v);
    }

    pub(crate) fn push_note_off(&self, pitch: i16) {
        let p = u32::try_from(pitch.clamp(0, 127)).unwrap_or(48);
        self.push_raw((KIND_NOTE_OFF << 16) | (p << 8));
    }

    pub(crate) fn push_pad_on(&self, pad_idx: usize, velocity: f32) {
        let idx = u32::try_from(pad_idx.min(NUM_PADS - 1)).unwrap_or(0);
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round() as u32;
        self.push_raw((KIND_PAD_ON << 16) | (idx << 8) | v);
    }

    pub(crate) fn push_pad_off(&self, pad_idx: usize) {
        let idx = u32::try_from(pad_idx.min(NUM_PADS - 1)).unwrap_or(0);
        self.push_raw((KIND_PAD_OFF << 16) | (idx << 8));
    }

    pub(crate) fn push_all_notes_off(&self) {
        self.push_raw(KIND_ALL_NOTES_OFF << 16);
    }

    fn push_raw(&self, packed: u32) {
        let tail = self.ring_tail.load(Ordering::Relaxed);
        let next = tail.wrapping_add(1);
        let head = self.ring_head.load(Ordering::Acquire);
        if next.wrapping_sub(head) > RING_CAPACITY {
            return;
        }
        self.ring_slots[tail & RING_MASK].store(packed, Ordering::Relaxed);
        self.ring_tail.store(next, Ordering::Release);
    }

    #[must_use]
    pub(crate) fn pop_note_event(&self) -> Option<UiNoteEvent> {
        let head = self.ring_head.load(Ordering::Relaxed);
        let tail = self.ring_tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let packed = self.ring_slots[head & RING_MASK].load(Ordering::Relaxed);
        self.ring_head
            .store(head.wrapping_add(1), Ordering::Release);

        let kind = packed >> 16;
        let arg = (packed >> 8) & 0x7F;
        let velocity = f32::from(u8::try_from(packed & 0x7F).unwrap_or(100)) / 127.0;
        match kind {
            KIND_NOTE_ON => Some(UiNoteEvent::NoteOn {
                pitch: i16::try_from(arg).unwrap_or(48),
                velocity,
            }),
            KIND_NOTE_OFF => Some(UiNoteEvent::NoteOff {
                pitch: i16::try_from(arg).unwrap_or(48),
            }),
            KIND_PAD_ON => Some(UiNoteEvent::PadOn {
                pad_idx: usize::try_from(arg).unwrap_or(0),
                velocity,
            }),
            KIND_PAD_OFF => Some(UiNoteEvent::PadOff {
                pad_idx: usize::try_from(arg).unwrap_or(0),
            }),
            KIND_ALL_NOTES_OFF => Some(UiNoteEvent::AllNotesOff),
            _ => None,
        }
    }
}

fn materialize_decoded_pads(
    decoded: DecodedState,
    load_wav: impl Fn(&Path) -> Result<SampleBuffer, WavError>,
) -> [PadState; NUM_PADS] {
    let mut new_pads: [PadState; NUM_PADS] = std::array::from_fn(PadState::empty);
    for (i, pad_dec) in decoded.pads.into_iter().enumerate().take(NUM_PADS) {
        let (buffer, is_recorded, built_in) = if let Some(embedded) = pad_dec.embedded_audio {
            (Some(Arc::new(embedded)), true, None)
        } else if let Some(path) = pad_dec.file_path.as_deref() {
            (load_wav(Path::new(path)).ok().map(Arc::new), false, None)
        } else if let Some(sample) = pad_dec.built_in {
            (Some(Arc::new(sample.synthesize())), false, Some(sample))
        } else if i == 0 && pad_dec.name == "Warm Keys" {
            (
                Some(Arc::new(BuiltInSample::WarmKeys.synthesize())),
                false,
                Some(BuiltInSample::WarmKeys),
            )
        } else {
            (None, false, None)
        };
        new_pads[i] = PadState {
            name: pad_dec.name,
            file_path: pad_dec.file_path,
            is_recorded,
            built_in,
            config: pad_dec.config,
            buffer,
        };
    }
    new_pads
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_free_bridge_round_trips_all_event_kinds() {
        let bridge = SharedAudioBridge::new();
        bridge.push_note_on(60, 1.0);
        bridge.push_note_off(60);
        bridge.push_pad_on(3, 0.5);
        bridge.push_pad_off(3);
        bridge.push_all_notes_off();

        assert!(matches!(
            bridge.pop_note_event(),
            Some(UiNoteEvent::NoteOn { pitch: 60, .. })
        ));
        assert_eq!(
            bridge.pop_note_event(),
            Some(UiNoteEvent::NoteOff { pitch: 60 })
        );
        assert!(matches!(
            bridge.pop_note_event(),
            Some(UiNoteEvent::PadOn { pad_idx: 3, .. })
        ));
        assert_eq!(
            bridge.pop_note_event(),
            Some(UiNoteEvent::PadOff { pad_idx: 3 })
        );
        assert_eq!(bridge.pop_note_event(), Some(UiNoteEvent::AllNotesOff));
        assert_eq!(bridge.pop_note_event(), None);
    }

    #[test]
    fn restore_state_with_uses_injected_loader() {
        let bridge = SharedAudioBridge::new();
        let sample = SampleBuffer::from_stereo(48_000, vec![0.25; 16], vec![0.25; 16]);
        let name = bridge
            .load_pad_buffer(2, "/virtual/kick.wav", sample)
            .expect("pad load succeeds");
        assert_eq!(name, "kick.wav");

        let bytes = bridge.serialize_state();
        let restored = SharedAudioBridge::new();
        restored.restore_state_with(&bytes, |p| {
            assert_eq!(p, Path::new("/virtual/kick.wav"));
            Ok(SampleBuffer::from_stereo(
                48_000,
                vec![0.5; 8],
                vec![0.5; 8],
            ))
        });

        let pads = restored.snapshot_pads();
        assert_eq!(pads[2].name, "kick");
        assert_eq!(pads[2].buffer.as_ref().map(|b| b.len()), Some(8));
    }

    #[test]
    fn rename_pad_trims_caps_and_ignores_blank_input() {
        let bridge = SharedAudioBridge::new();

        // Arrange / Act: rename with surrounding spaces and control chars.
        let stored = bridge.rename_pad(1, "  Snare\tHit\n  ");
        assert_eq!(stored.as_deref(), Some("SnareHit"));
        assert_eq!(bridge.snapshot_pads()[1].name, "SnareHit");

        // Blank input leaves existing name unchanged.
        assert_eq!(bridge.rename_pad(1, "   \t\n  "), None);
        assert_eq!(bridge.snapshot_pads()[1].name, "SnareHit");

        // Long input is capped at MAX_PAD_NAME_CHARS (24).
        let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
        let capped = bridge.rename_pad(1, long);
        assert_eq!(capped.as_deref(), Some("ABCDEFGHIJKLMNOPQRSTUVWX"));
        assert_eq!(bridge.snapshot_pads()[1].name, "ABCDEFGHIJKLMNOPQRSTUVWX");

        // Out-of-bounds pad index is ignored.
        assert_eq!(bridge.rename_pad(NUM_PADS, "Nope"), None);
    }

    #[test]
    fn renamed_starter_pad_preserves_audio_across_state_round_trip() {
        let bridge = SharedAudioBridge::new();
        assert!(bridge.snapshot_pads()[0].buffer.is_some());

        assert_eq!(
            bridge.rename_pad(0, "Electric Keys").as_deref(),
            Some("Electric Keys")
        );

        let bytes = bridge.serialize_state();
        let restored = SharedAudioBridge::new();
        restored.clear_all_pads();
        restored.restore_state_with(&bytes, |_| Err(WavError::InvalidHeader));

        let pads = restored.snapshot_pads();
        assert_eq!(pads[0].name, "Electric Keys");
        assert!(
            pads[0].buffer.is_some(),
            "renamed starter pad should keep starter sample on reload"
        );
    }

    #[test]
    fn preset_lifecycle_protects_factory_swaps_pads_and_reverts() {
        let bridge = SharedAudioBridge::with_preset_dir(None);
        let initial = bridge.preset_snapshot();
        assert_eq!(initial.active_name, "Default Drumkit");
        assert!(initial.is_factory);
        assert!(!initial.is_modified);
        assert_eq!(bridge.snapshot_pads()[0].name, "Kick");

        // Modifying a pad marks the preset dirty; saving factory preset is blocked.
        bridge.update_pad_config(0, |c| c.gain = 0.42);
        assert!(bridge.is_preset_modified());
        assert!(matches!(
            bridge.save_preset(),
            Err(PresetError::FactoryReadOnly)
        ));
        assert!(bridge.is_preset_modified());

        // Revert restores the original Kick gain and clears dirty state.
        assert_eq!(bridge.revert_preset(), "Default Drumkit");
        assert!(!bridge.is_preset_modified());
        assert!((bridge.snapshot_pads()[0].config.gain - 0.92).abs() < 1e-4);

        // Save As creates a custom user preset with modified pads.
        bridge.update_pad_config(0, |c| c.gain = 0.35);
        assert_eq!(
            bridge.rename_pad(0, "Sub Kick").as_deref(),
            Some("Sub Kick")
        );
        assert_eq!(
            bridge.save_preset_as("Club Kit").expect("save as"),
            "Club Kit"
        );
        let after_save = bridge.preset_snapshot();
        assert_eq!(after_save.active_name, "Club Kit");
        assert!(!after_save.is_factory);
        assert!(!after_save.is_modified);

        // Switching back to Default Drumkit restores Kick name & gain.
        assert_eq!(
            bridge.select_preset(0).expect("select factory"),
            "Default Drumkit"
        );
        assert_eq!(bridge.snapshot_pads()[0].name, "Kick");
        assert!((bridge.snapshot_pads()[0].config.gain - 0.92).abs() < 1e-4);
        assert!(!bridge.is_preset_modified());

        // Switching to Club Kit restores Sub Kick & custom gain.
        assert_eq!(bridge.select_preset(1).expect("select user"), "Club Kit");
        assert_eq!(bridge.snapshot_pads()[0].name, "Sub Kick");
        assert!((bridge.snapshot_pads()[0].config.gain - 0.35).abs() < 1e-4);
        assert!(!bridge.is_preset_modified());

        // Deleting active user preset falls back to Default Drumkit cleanly.
        assert_eq!(bridge.delete_preset(1).expect("delete user"), "Club Kit");
        let after_delete = bridge.preset_snapshot();
        assert_eq!(after_delete.active_name, "Default Drumkit");
        assert!(after_delete.is_factory);
        assert!(!after_delete.is_modified);
        assert_eq!(bridge.snapshot_pads()[0].name, "Kick");
    }

    #[test]
    fn vst3_state_round_trip_preserves_preset_dirty_flag() {
        let bridge = SharedAudioBridge::with_preset_dir(None);
        bridge.update_pad_config(0, |c| c.gain = 0.5);
        assert!(bridge.is_preset_modified());

        let bytes = bridge.serialize_state();
        let restored = SharedAudioBridge::with_preset_dir(None);
        restored.restore_state(&bytes);

        let snap = restored.preset_snapshot();
        assert_eq!(snap.active_name, "Default Drumkit");
        assert!(snap.is_factory);
        assert!(snap.is_modified);
        assert!((restored.snapshot_pads()[0].config.gain - 0.5).abs() < 1e-4);
    }
}
