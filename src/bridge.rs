//! Lock-free bridge shared between the audio processor, VST3 state stream, and UI.

#![cfg_attr(
    not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
    expect(
        dead_code,
        reason = "UI-side methods are called by native window backends (win32/x11/macos)"
    )
)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::sampler::{
    NUM_PADS, PadConfig, PadState, SamplerEngine, create_starter_sample, decode_state,
    encode_state, sanitize_pad_name,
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
        let mut pads: [PadState; NUM_PADS] = std::array::from_fn(PadState::empty);
        pads[0].name = String::from("Warm Keys");
        pads[0].is_starter = true;
        pads[0].buffer = Some(Arc::new(create_starter_sample()));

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
            if guard[idx].name == format!("Pad {}", idx + 1) {
                guard[idx].name = format!("Rec {}", idx + 1);
            }
            guard[idx].file_path = None;
            guard[idx].is_recorded = true;
            guard[idx].is_starter = false;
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
            guard[idx].is_starter = false;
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
    pub(crate) fn serialize_state(&self) -> Vec<u8> {
        let guard = match self.pads.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        encode_state(self.gain(), &guard)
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
            let mut new_pads: [PadState; NUM_PADS] = std::array::from_fn(PadState::empty);
            for (i, pad_dec) in decoded.pads.into_iter().enumerate().take(NUM_PADS) {
                let (buffer, is_recorded, is_starter) =
                    if let Some(embedded) = pad_dec.embedded_audio {
                        (Some(Arc::new(embedded)), true, false)
                    } else if let Some(path) = pad_dec.file_path.as_deref() {
                        (load_wav(Path::new(path)).ok().map(Arc::new), false, false)
                    } else if pad_dec.is_starter || (i == 0 && pad_dec.name == "Warm Keys") {
                        (Some(Arc::new(create_starter_sample())), false, true)
                    } else {
                        (None, false, false)
                    };
                new_pads[i] = PadState {
                    name: pad_dec.name,
                    file_path: pad_dec.file_path,
                    is_recorded,
                    is_starter,
                    config: pad_dec.config,
                    buffer,
                };
            }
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
}
