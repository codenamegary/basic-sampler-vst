//! Platform-independent sampler UI state, hit testing, lock-free UI-to-audio bridge,
//! real waveform rendering, draggable key-region lanes, and software framebuffer drawing.

#[cfg(any(target_os = "windows", test))]
use crate::draw::{Framebuffer, Rect, blend_rgb, measure_text_width};
use crate::sampler::{
    NUM_PADS, PadConfig, PadState, SamplerEngine, create_starter_sample, decode_state, encode_state,
};
#[cfg(any(target_os = "windows", test))]
use crate::wav::WavError;
use crate::wav::{SampleBuffer, load_wav_file};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const VIEW_WIDTH: i32 = 1020;
pub(crate) const VIEW_HEIGHT: i32 = 640;
pub(crate) const DEFAULT_GAIN: f64 = 0.8;

#[cfg(any(target_os = "windows", test))]
const COLOR_CHASSIS: u32 = 0x0021_2328;
#[cfg(any(target_os = "windows", test))]
const COLOR_PANEL: u32 = 0x0027_2A30;
#[cfg(any(target_os = "windows", test))]
const COLOR_RECESS: u32 = 0x0018_1A1E;
#[cfg(any(target_os = "windows", test))]
const COLOR_RAISED: u32 = 0x002F_333B;
#[cfg(any(target_os = "windows", test))]
const COLOR_SEAM: u32 = 0x0033_3740;
#[cfg(any(target_os = "windows", test))]
const COLOR_TEXT: u32 = 0x00EE_F0F4;
#[cfg(any(target_os = "windows", test))]
const COLOR_TEXT_MUTED: u32 = 0x0098_9FA9;
#[cfg(any(target_os = "windows", test))]
const COLOR_TEXT_DARK: u32 = 0x0014_161A;
#[cfg(any(target_os = "windows", test))]
const COLOR_WHITE_KEY: u32 = 0x00EC_EEF1;
#[cfg(any(target_os = "windows", test))]
const COLOR_WHITE_KEY_BORDER: u32 = 0x00C5_CBD4;
#[cfg(any(target_os = "windows", test))]
const COLOR_BLACK_KEY: u32 = 0x001C_1E23;
#[cfg(any(target_os = "windows", test))]
const COLOR_REC_SOFT: u32 = 0x00B8_4640;
#[cfg(any(target_os = "windows", test))]
const COLOR_REC_BRIGHT: u32 = 0x00FF_5B4F;

#[cfg(any(target_os = "windows", test))]
const PAD_COLORS: [u32; NUM_PADS] = [
    0x00E5_9A3C,
    0x004C_9BE8,
    0x005A_B57B,
    0x00DF_6458,
    0x00D8_BF4C,
    0x009A_7BE0,
    0x0047_B3B0,
    0x00D6_6FA0,
];

#[cfg(any(target_os = "windows", test))]
const PIANO_NOTE_COUNT: i16 = 49; // 4 full octaves inclusive

const RING_CAPACITY: usize = 64;
const RING_MASK: usize = RING_CAPACITY - 1;

const CAPTURE_CAPACITY: usize = 65_536;
const CAPTURE_MASK: usize = CAPTURE_CAPACITY - 1;
#[cfg(any(target_os = "windows", test))]
const MAX_RECORD_SECONDS: usize = 60;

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

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiMouseResult {
    pub(crate) dirty: bool,
    pub(crate) open_file_dialog: bool,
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn start_recording(&self) {
        let tail = self.capture_tail.load(Ordering::Acquire);
        self.capture_head.store(tail, Ordering::Release);
        self.recording_active.store(true, Ordering::Release);
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn stop_recording(&self) {
        self.recording_active.store(false, Ordering::Release);
    }

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn snapshot_pads(&self) -> [PadState; NUM_PADS] {
        match self.pads.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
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

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn load_pad_wav(&self, idx: usize, path: &str) -> Result<String, WavError> {
        if idx >= NUM_PADS {
            return Err(WavError::InvalidHeader);
        }
        let decoded = Arc::new(load_wav_file(Path::new(path))?);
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
        if let Some(decoded) = decode_state(bytes) {
            self.set_gain(decoded.master_gain);
            let mut new_pads: [PadState; NUM_PADS] = std::array::from_fn(PadState::empty);
            for (i, pad_dec) in decoded.pads.into_iter().enumerate().take(NUM_PADS) {
                let (buffer, is_recorded) = if let Some(embedded) = pad_dec.embedded_audio {
                    (Some(Arc::new(embedded)), true)
                } else if let Some(path) = pad_dec.file_path.as_deref() {
                    (load_wav_file(Path::new(path)).ok().map(Arc::new), false)
                } else if i == 0 && pad_dec.name == "Warm Keys" {
                    (Some(Arc::new(create_starter_sample())), false)
                } else {
                    (None, false)
                };
                new_pads[i] = PadState {
                    name: pad_dec.name,
                    file_path: pad_dec.file_path,
                    is_recorded,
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

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn push_note_on(&self, pitch: i16, velocity: f32) {
        let p = u32::try_from(pitch.clamp(0, 127)).unwrap_or(48);
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round() as u32;
        self.push_raw((KIND_NOTE_ON << 16) | (p << 8) | v);
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn push_note_off(&self, pitch: i16) {
        let p = u32::try_from(pitch.clamp(0, 127)).unwrap_or(48);
        self.push_raw((KIND_NOTE_OFF << 16) | (p << 8));
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn push_pad_on(&self, pad_idx: usize, velocity: f32) {
        let idx = u32::try_from(pad_idx.min(NUM_PADS - 1)).unwrap_or(0);
        let v = (velocity.clamp(0.0, 1.0) * 127.0).round() as u32;
        self.push_raw((KIND_PAD_ON << 16) | (idx << 8) | v);
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn push_pad_off(&self, pad_idx: usize) {
        let idx = u32::try_from(pad_idx.min(NUM_PADS - 1)).unwrap_or(0);
        self.push_raw((KIND_PAD_OFF << 16) | (idx << 8));
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn push_all_notes_off(&self) {
        self.push_raw(KIND_ALL_NOTES_OFF << 16);
    }

    #[cfg(any(target_os = "windows", test))]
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

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum TrimHandle {
    Start,
    End,
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum AdsrHandle {
    Attack,
    DecaySustain,
    Release,
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ZoneDragMode {
    Left,
    Right,
    Move {
        start_note: i16,
        orig_low: i16,
        orig_high: i16,
        orig_root: i16,
    },
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    Fader(usize),
    Pan,
    Trim(TrimHandle),
    Adsr(AdsrHandle),
    Zone { pad_idx: usize, mode: ZoneDragMode },
    PianoKey(i16),
    PadPlay(usize),
    PadRecord(usize),
    RecBtn(usize),
    AuditionBtn(usize),
}

#[cfg(any(target_os = "windows", test))]
struct ZoneBarLayout {
    pad_idx: usize,
    bar_rect: Rect,
}

#[cfg(any(target_os = "windows", test))]
pub(crate) struct SamplerUi {
    bridge: Arc<SharedAudioBridge>,
    width: i32,
    height: i32,
    pads: [PadState; NUM_PADS],
    selected_pad: usize,
    hovered_pad: Option<usize>,
    ctrl_held: bool,
    view_base_note: i16,
    active_drag: Option<DragTarget>,
    pressed_note: Option<i16>,
    rec_left: Vec<f32>,
    rec_right: Vec<f32>,
    status_text: String,
}

#[cfg(any(target_os = "windows", test))]
impl SamplerUi {
    #[must_use]
    pub(crate) fn new(bridge: Arc<SharedAudioBridge>) -> Self {
        let pads = bridge.snapshot_pads();
        Self {
            bridge,
            width: VIEW_WIDTH,
            height: VIEW_HEIGHT,
            pads,
            selected_pad: 0,
            hovered_pad: None,
            ctrl_held: false,
            view_base_note: 36, // C2
            active_drag: None,
            pressed_note: None,
            rec_left: Vec::new(),
            rec_right: Vec::new(),
            status_text: String::new(),
        }
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        self.width = width.max(640);
        self.height = height.max(480);
    }

    pub(crate) fn on_timer(&mut self, ctrl_held: bool) -> bool {
        let mut dirty = self.set_ctrl_held(ctrl_held);
        if self.recording_pad().is_some() {
            let max_frames =
                usize::try_from(self.bridge.sample_rate()).unwrap_or(44_100) * MAX_RECORD_SECONDS;
            self.bridge
                .drain_captured_frames(&mut self.rec_left, &mut self.rec_right, max_frames);
            dirty = true;
        }
        dirty
    }

    fn recording_pad(&self) -> Option<usize> {
        match self.active_drag {
            Some(DragTarget::PadRecord(idx) | DragTarget::RecBtn(idx)) => Some(idx),
            _ => None,
        }
    }

    fn begin_recording(&mut self, pad_idx: usize, drag: DragTarget) {
        self.selected_pad = pad_idx;
        self.rec_left.clear();
        self.rec_right.clear();
        self.active_drag = Some(drag);
        self.bridge.start_recording();
        self.status_text = format!("Recording Pad {} (release to stop)", pad_idx + 1);
    }

    fn finish_recording(&mut self, pad_idx: usize) {
        self.bridge.stop_recording();
        let sr = self.bridge.sample_rate();
        let max_frames = usize::try_from(sr).unwrap_or(44_100) * MAX_RECORD_SECONDS;
        self.bridge
            .drain_captured_frames(&mut self.rec_left, &mut self.rec_right, max_frames);

        let left = std::mem::take(&mut self.rec_left);
        let right = std::mem::take(&mut self.rec_right);
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()));

        if left.is_empty() || peak < 1e-6 {
            let (ni, ch, act_mask, sil) = self.bridge.input_diag();
            let frames = left.len();
            self.status_text =
                format!("No sidechain audio (in={ni} ch={ch} act={act_mask} sil={sil} f={frames})");
        } else {
            let secs = left.len() as f32 / sr as f32;
            self.bridge.commit_recorded_pad(pad_idx, sr, left, right);
            self.pads = self.bridge.snapshot_pads();
            self.status_text = format!("Recorded {secs:.2}s onto Pad {}", pad_idx + 1);
        }
    }

    pub(crate) fn set_ctrl_held(&mut self, held: bool) -> bool {
        if self.ctrl_held == held {
            return false;
        }
        self.ctrl_held = held;
        true
    }

    pub(crate) fn on_mouse_move(&mut self, x: i32, y: i32, ctrl_held: bool) -> bool {
        let mut dirty = self.set_ctrl_held(ctrl_held);

        match self.active_drag {
            Some(DragTarget::Fader(idx)) => {
                self.update_fader_from_y(idx, y);
                return true;
            }
            Some(DragTarget::Pan) => {
                self.update_pan_from_x(x);
                return true;
            }
            Some(DragTarget::Trim(handle)) => {
                self.update_trim_from_x(handle, x);
                return true;
            }
            Some(DragTarget::Adsr(handle)) => {
                self.update_adsr_from_xy(handle, x, y);
                return true;
            }
            Some(DragTarget::Zone { pad_idx, mode }) => {
                self.update_zone_from_x(pad_idx, mode, x);
                return true;
            }
            Some(DragTarget::PianoKey(prev_note)) => {
                if let Some(note) = self.hit_test_piano(x, y)
                    && note != prev_note
                {
                    self.bridge.push_note_off(prev_note);
                    self.bridge.push_note_on(note, 0.85);
                    self.pressed_note = Some(note);
                    self.active_drag = Some(DragTarget::PianoKey(note));
                    return true;
                }
                return dirty;
            }
            _ => {}
        }

        let new_hover = self.hit_test_pad(x, y);
        if new_hover != self.hovered_pad {
            self.hovered_pad = new_hover;
            dirty = true;
        }
        dirty
    }

    pub(crate) fn on_mouse_down(
        &mut self,
        x: i32,
        y: i32,
        ctrl_held: bool,
        shift_held: bool,
    ) -> UiMouseResult {
        self.ctrl_held = ctrl_held;

        // Topbar Stop all button
        if self.stop_all_btn_rect().contains(x, y) {
            self.bridge.push_all_notes_off();
            self.pressed_note = None;
            self.status_text = String::from("Stopped all voices");
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Clear all pads button
        if self.clear_all_btn_rect().contains(x, y) {
            self.bridge.clear_all_pads();
            self.pads = self.bridge.snapshot_pads();
            self.status_text = String::from("Cleared all pads");
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Inspector header buttons: Rec (hold), Load, Play, Clear
        if self.rec_btn_rect().contains(x, y) {
            let pad_idx = self.selected_pad;
            self.begin_recording(pad_idx, DragTarget::RecBtn(pad_idx));
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }
        if self.load_btn_rect().contains(x, y) {
            return UiMouseResult {
                dirty: false,
                open_file_dialog: true,
            };
        }
        if self.play_btn_rect().contains(x, y) {
            let pad_idx = self.selected_pad;
            self.active_drag = Some(DragTarget::AuditionBtn(pad_idx));
            self.bridge.push_pad_on(pad_idx, 0.9);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }
        if self.clear_pad_btn_rect().contains(x, y) {
            let pad_idx = self.selected_pad;
            self.bridge.clear_pad(pad_idx);
            self.pads = self.bridge.snapshot_pads();
            self.status_text = format!("Cleared Pad {}", pad_idx + 1);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Pads grid
        if let Some(pad_idx) = self.hit_test_pad(x, y) {
            self.selected_pad = pad_idx;
            if ctrl_held {
                self.begin_recording(pad_idx, DragTarget::PadRecord(pad_idx));
            } else {
                self.active_drag = Some(DragTarget::PadPlay(pad_idx));
                self.bridge.push_pad_on(pad_idx, 0.9);
            }
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Waveform trim dragging
        let wave_rect = self.waveform_rect();
        if wave_rect.contains(x, y) && self.pads[self.selected_pad].buffer.is_some() {
            let cfg = self.pads[self.selected_pad].config;
            let inner_x = wave_rect.x + 6;
            let inner_w = (wave_rect.w - 12).max(1) as f32;
            let norm_x = ((x - inner_x) as f32 / inner_w).clamp(0.0, 1.0);
            let handle = if (norm_x - cfg.trim_start).abs() <= (norm_x - cfg.trim_end).abs() {
                TrimHandle::Start
            } else {
                TrimHandle::End
            };
            self.active_drag = Some(DragTarget::Trim(handle));
            self.update_trim_from_x(handle, x);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // ADSR curve breakpoint dragging
        let adsr_rect = self.adsr_rect();
        if adsr_rect.contains(x, y) {
            let handle = self.nearest_adsr_handle(adsr_rect, x, y);
            self.active_drag = Some(DragTarget::Adsr(handle));
            self.update_adsr_from_xy(handle, x, y);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // 5 vertical faders (A, D, S, R, Level)
        for fader_idx in 0..5 {
            if self.fader_hit_rect(fader_idx).contains(x, y) {
                self.active_drag = Some(DragTarget::Fader(fader_idx));
                self.update_fader_from_y(fader_idx, y);
                return UiMouseResult {
                    dirty: true,
                    open_file_dialog: false,
                };
            }
        }

        // Low / Root / High note steppers
        if self.handle_stepper_click(x, y) {
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Pitch track / One-shot / Mute toggles
        if self.pitch_toggle_rect().contains(x, y) {
            self.update_selected_config(|c| c.pitch_track = !c.pitch_track);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }
        if self.oneshot_toggle_rect().contains(x, y) {
            self.update_selected_config(|c| c.one_shot = !c.one_shot);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }
        if self.mute_toggle_rect().contains(x, y) {
            self.update_selected_config(|c| c.muted = !c.muted);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Pan slider
        let pan_hit = self.pan_hit_rect();
        if pan_hit.contains(x, y) {
            self.active_drag = Some(DragTarget::Pan);
            self.update_pan_from_x(x);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Octave shift buttons
        if self.oct_down_rect().contains(x, y) {
            self.shift_octave(-12);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }
        if self.oct_up_rect().contains(x, y) {
            self.shift_octave(12);
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        // Draggable key-region zone bars
        for layout in self.compute_zone_bars() {
            if layout.bar_rect.contains(x, y) {
                self.selected_pad = layout.pad_idx;
                let cfg = self.pads[layout.pad_idx].config;
                let handle_w = 10.min(layout.bar_rect.w / 3).max(4);
                let mode = if x < layout.bar_rect.x + handle_w {
                    ZoneDragMode::Left
                } else if x >= layout.bar_rect.x + layout.bar_rect.w - handle_w {
                    ZoneDragMode::Right
                } else {
                    ZoneDragMode::Move {
                        start_note: self.x_to_midi_note(x),
                        orig_low: cfg.low_note,
                        orig_high: cfg.high_note,
                        orig_root: cfg.root_note,
                    }
                };
                self.active_drag = Some(DragTarget::Zone {
                    pad_idx: layout.pad_idx,
                    mode,
                });
                return UiMouseResult {
                    dirty: true,
                    open_file_dialog: false,
                };
            }
        }

        // Playable piano keys (Shift+Click sets selected pad root note)
        if let Some(note) = self.hit_test_piano(x, y) {
            if shift_held {
                self.update_selected_config(|c| {
                    c.root_note = note;
                    if note < c.low_note {
                        c.low_note = note;
                    }
                    if note > c.high_note {
                        c.high_note = note;
                    }
                });
                self.status_text = format!("Root set to {}", note_name(note));
            } else {
                self.active_drag = Some(DragTarget::PianoKey(note));
                self.pressed_note = Some(note);
                self.bridge.push_note_on(note, 0.85);
            }
            return UiMouseResult {
                dirty: true,
                open_file_dialog: false,
            };
        }

        UiMouseResult::default()
    }

    pub(crate) fn on_mouse_up(&mut self) -> bool {
        let Some(drag) = self.active_drag.take() else {
            return false;
        };
        match drag {
            DragTarget::PadPlay(pad_idx) | DragTarget::AuditionBtn(pad_idx) => {
                self.bridge.push_pad_off(pad_idx);
            }
            DragTarget::PianoKey(note) => {
                self.bridge.push_note_off(note);
                self.pressed_note = None;
            }
            DragTarget::PadRecord(pad_idx) | DragTarget::RecBtn(pad_idx) => {
                self.finish_recording(pad_idx);
            }
            DragTarget::Fader(_)
            | DragTarget::Pan
            | DragTarget::Trim(_)
            | DragTarget::Adsr(_)
            | DragTarget::Zone { .. } => {}
        }
        true
    }

    pub(crate) fn load_file_into_selected_pad(&mut self, path: &str) -> bool {
        self.load_file_into_pad(self.selected_pad, path)
    }

    pub(crate) fn on_file_dropped(&mut self, x: i32, y: i32, path: &str) -> bool {
        let target_pad = self.hit_test_pad(x, y).unwrap_or(self.selected_pad);
        self.load_file_into_pad(target_pad, path)
    }

    fn load_file_into_pad(&mut self, target_pad: usize, path: &str) -> bool {
        self.selected_pad = target_pad;
        match self.bridge.load_pad_wav(target_pad, path) {
            Ok(file_name) => {
                self.pads = self.bridge.snapshot_pads();
                self.status_text = format!("Loaded {file_name}");
            }
            Err(err) => {
                self.status_text = format!("WAV error: {err}");
            }
        }
        true
    }

    fn update_selected_config(&mut self, f: impl Fn(&mut PadConfig)) {
        let idx = self.selected_pad;
        f(&mut self.pads[idx].config);
        self.bridge.update_pad_config(idx, f);
    }

    fn shift_octave(&mut self, delta: i16) {
        let max_base = 127 - PIANO_NOTE_COUNT + 1;
        self.view_base_note = (self.view_base_note + delta).clamp(0, max_base);
    }

    fn handle_stepper_click(&mut self, x: i32, y: i32) -> bool {
        for col in 0..3 {
            let (dec_rect, inc_rect) = self.stepper_button_rects(col);
            let delta = if dec_rect.contains(x, y) {
                -1
            } else if inc_rect.contains(x, y) {
                1
            } else {
                continue;
            };
            self.update_selected_config(|c| match col {
                0 => {
                    c.low_note = (c.low_note + delta).clamp(0, c.high_note);
                }
                1 => {
                    c.root_note = (c.root_note + delta).clamp(0, 127);
                }
                _ => {
                    c.high_note = (c.high_note + delta).clamp(c.low_note, 127);
                }
            });
            return true;
        }
        false
    }

    // ========================================================================
    // Rendering
    // ========================================================================

    pub(crate) fn render(&self, fb: &mut Framebuffer) {
        fb.clear(COLOR_CHASSIS);

        // Top bar
        fb.fill_rect(Rect::new(0, 0, self.width, 44), COLOR_PANEL);
        fb.fill_rect(Rect::new(0, 44, self.width, 1), COLOR_SEAM);
        fb.draw_text(20, 15, "Sampler", COLOR_TEXT, 2);

        if !self.status_text.is_empty() {
            let trimmed: String = self.status_text.chars().take(64).collect();
            let w = measure_text_width(&trimmed, 1);
            let stop_btn = self.stop_all_btn_rect();
            fb.draw_text(
                (stop_btn.x - w - 16).max(160),
                19,
                &trimmed,
                COLOR_TEXT_MUTED,
                1,
            );
        }
        draw_button(fb, self.stop_all_btn_rect(), "Stop all", false, COLOR_TEXT);

        // Structural seams
        fb.fill_rect(Rect::new(330, 45, 1, 351), COLOR_SEAM);
        fb.fill_rect(Rect::new(0, 396, self.width, 1), COLOR_SEAM);

        self.render_pads(fb);
        self.render_inspector(fb);
        self.render_layers_and_piano(fb);
    }

    fn render_pads(&self, fb: &mut Framebuffer) {
        fb.draw_text(20, 58, "Pads", COLOR_TEXT_MUTED, 1);
        draw_button(fb, self.clear_all_btn_rect(), "Clear", false, COLOR_TEXT);

        for (idx, pad) in self.pads.iter().enumerate() {
            let rect = self.pad_rect(idx);
            let pad_color = PAD_COLORS[idx];
            let is_loaded = pad.buffer.is_some();
            let is_selected = idx == self.selected_pad;
            let is_hovered = self.hovered_pad == Some(idx);
            let is_recording = self.recording_pad() == Some(idx);
            let is_playing = self.active_drag == Some(DragTarget::PadPlay(idx));

            let mut base_fill = if is_loaded {
                pad_color
            } else {
                blend_rgb(pad_color, COLOR_RECESS, 44)
            };
            if pad.config.muted {
                base_fill = blend_rgb(base_fill, COLOR_RECESS, 95);
            }
            let fill = if is_playing {
                blend_rgb(0x00FF_FFFF, base_fill, 55)
            } else if is_hovered {
                blend_rgb(0x00FF_FFFF, base_fill, 18)
            } else {
                base_fill
            };

            fb.fill_rounded_rect(rect, 8, fill);

            if is_recording {
                fb.stroke_rounded_rect(rect, 8, 3, COLOR_REC_BRIGHT);
            } else if self.ctrl_held {
                let border = if is_hovered {
                    COLOR_REC_BRIGHT
                } else {
                    COLOR_REC_SOFT
                };
                fb.stroke_rounded_rect(rect, 8, 2, border);
            } else if is_selected {
                fb.stroke_rounded_rect(
                    Rect::new(rect.x - 2, rect.y - 2, rect.w + 4, rect.h + 4),
                    10,
                    2,
                    COLOR_TEXT,
                );
            } else if !is_loaded {
                fb.stroke_rounded_rect(rect, 8, 1, blend_rgb(pad_color, COLOR_RECESS, 75));
            }

            let text_color = if is_loaded && !pad.config.muted {
                COLOR_TEXT_DARK
            } else {
                blend_rgb(pad_color, COLOR_TEXT_MUTED, 140)
            };
            let scale = if pad.name.chars().count() > 10 { 1 } else { 2 };
            fb.draw_text_centered(rect, &pad.name, text_color, scale);
        }
    }

    fn render_inspector(&self, fb: &mut Framebuffer) {
        let pad = &self.pads[self.selected_pad];
        let pad_color = PAD_COLORS[self.selected_pad];

        // Header + Rec / Load / Play / Clear buttons
        fb.fill_rounded_rect(Rect::new(352, 55, 14, 14), 3, pad_color);
        fb.draw_text(374, 55, &pad.name, COLOR_TEXT, 2);

        let recording = self.recording_pad().is_some();
        draw_rec_button(fb, self.rec_btn_rect(), recording);
        draw_button(fb, self.load_btn_rect(), "Load", false, pad_color);
        let playing = self.active_drag == Some(DragTarget::AuditionBtn(self.selected_pad));
        draw_button(fb, self.play_btn_rect(), "Play", playing, pad_color);
        draw_button(fb, self.clear_pad_btn_rect(), "Clear", false, pad_color);

        // Waveform bay
        let wave_rect = self.waveform_rect();
        fb.fill_rounded_rect(wave_rect, 8, COLOR_RECESS);
        fb.stroke_rounded_rect(
            wave_rect,
            8,
            if recording { 2 } else { 1 },
            if recording {
                COLOR_REC_BRIGHT
            } else {
                COLOR_SEAM
            },
        );
        fb.fill_rect(
            Rect::new(
                wave_rect.x + 8,
                wave_rect.y + wave_rect.h / 2,
                wave_rect.w - 16,
                1,
            ),
            0x0026_2A31,
        );

        if recording {
            self.render_recording_meter(fb, wave_rect);
        } else if let Some(ref buffer) = pad.buffer {
            self.render_waveform(fb, wave_rect, buffer, pad_color, pad.config);
        } else {
            fb.draw_text_centered(
                wave_rect,
                "Drop a WAV, click Load, or hold Rec",
                COLOR_TEXT_MUTED,
                1,
            );
        }

        // ADSR curve preview
        let adsr_rect = self.adsr_rect();
        fb.fill_rounded_rect(adsr_rect, 6, COLOR_RECESS);
        self.render_adsr_curve(fb, adsr_rect, pad.config, pad_color);

        // 4 vertical ADSR faders + 1 tall vertical Level fader
        let labels = ["Attack", "Decay", "Sustain", "Release", "Level"];
        for (idx, label) in labels.iter().enumerate() {
            let track = self.fader_track_rect(idx);
            let norm = self.fader_norm(idx);
            let val_text = self.fader_text(idx);

            let val_rect = Rect::new(track.x - 18, track.y - 14, track.w + 36, 12);
            fb.draw_text_centered(val_rect, &val_text, COLOR_TEXT_MUTED, 1);

            fb.fill_rounded_rect(track, 6, COLOR_RECESS);
            fb.stroke_rounded_rect(track, 6, 1, COLOR_SEAM);

            let fill_h = ((track.h - 2) as f32 * norm).round() as i32;
            if fill_h > 0 {
                let fill_rect = Rect::new(
                    track.x + 1,
                    track.y + track.h - 1 - fill_h,
                    track.w - 2,
                    fill_h,
                );
                fb.fill_rounded_rect(fill_rect, 4, blend_rgb(pad_color, COLOR_RECESS, 210));
            }

            let thumb_y =
                (track.y + track.h - fill_h - 3).clamp(track.y + 2, track.y + track.h - 8);
            fb.fill_rounded_rect(
                Rect::new(track.x + 2, thumb_y, track.w - 4, 6),
                3,
                COLOR_TEXT,
            );

            let label_rect = Rect::new(track.x - 20, track.y + track.h + 6, track.w + 40, 12);
            fb.draw_text_centered(label_rect, label, COLOR_TEXT_MUTED, 1);
        }

        // Dividers around Level fader and right playback controls
        fb.fill_rect(Rect::new(704, 192, 1, 192), COLOR_SEAM);
        fb.fill_rect(Rect::new(774, 192, 1, 192), COLOR_SEAM);

        // Low / Root / High steppers
        let step_labels = ["Low", "Root", "High"];
        let step_notes = [
            pad.config.low_note,
            pad.config.root_note,
            pad.config.high_note,
        ];
        for col in 0..3 {
            let box_rect = self.stepper_box_rect(col);
            fb.draw_text(
                box_rect.x,
                box_rect.y - 13,
                step_labels[col],
                COLOR_TEXT_MUTED,
                1,
            );
            fb.fill_rounded_rect(box_rect, 5, COLOR_RECESS);
            fb.stroke_rounded_rect(box_rect, 5, 1, COLOR_SEAM);

            let (dec_rect, inc_rect) = self.stepper_button_rects(col);
            fb.draw_text_centered(dec_rect, "<", COLOR_TEXT_MUTED, 1);
            fb.draw_text_centered(inc_rect, ">", COLOR_TEXT_MUTED, 1);

            let note_str = note_name(step_notes[col]);
            fb.draw_text_centered(box_rect, &note_str, COLOR_TEXT, 1);
        }

        // Toggles: Pitch track, One-shot, Mute
        draw_toggle_pill(
            fb,
            self.pitch_toggle_rect(),
            "Pitch",
            pad.config.pitch_track,
            pad_color,
        );
        draw_toggle_pill(
            fb,
            self.oneshot_toggle_rect(),
            "One-shot",
            pad.config.one_shot,
            pad_color,
        );
        draw_toggle_pill(
            fb,
            self.mute_toggle_rect(),
            "Mute",
            pad.config.muted,
            COLOR_REC_BRIGHT,
        );

        // Horizontal Pan slider
        let pan_track = self.pan_track_rect();
        fb.draw_text(792, pan_track.y + 4, "Pan", COLOR_TEXT_MUTED, 1);
        fb.fill_rounded_rect(pan_track, 5, COLOR_RECESS);
        fb.stroke_rounded_rect(pan_track, 5, 1, COLOR_SEAM);

        let mid_x = pan_track.x + pan_track.w / 2;
        fb.fill_rect(
            Rect::new(mid_x, pan_track.y + 2, 1, pan_track.h - 4),
            COLOR_SEAM,
        );

        let pan_norm = ((pad.config.pan + 1.0) * 0.5).clamp(0.0, 1.0);
        let thumb_x = pan_track.x + ((pan_track.w - 8) as f32 * pan_norm).round() as i32;
        let fill_x0 = mid_x.min(thumb_x + 4);
        let fill_x1 = mid_x.max(thumb_x + 4);
        if fill_x1 > fill_x0 {
            fb.fill_rect(
                Rect::new(fill_x0, pan_track.y + 3, fill_x1 - fill_x0, pan_track.h - 6),
                blend_rgb(pad_color, COLOR_RECESS, 200),
            );
        }
        fb.fill_rounded_rect(
            Rect::new(thumb_x + 1, pan_track.y + 2, 6, pan_track.h - 4),
            2,
            COLOR_TEXT,
        );

        let pan_label = format_pan(pad.config.pan);
        fb.draw_text(
            pan_track.x + pan_track.w + 8,
            pan_track.y + 4,
            &pan_label,
            COLOR_TEXT_MUTED,
            1,
        );
    }

    fn render_waveform(
        &self,
        fb: &mut Framebuffer,
        rect: Rect,
        buffer: &SampleBuffer,
        color: u32,
        cfg: PadConfig,
    ) {
        let inner_x = rect.x + 6;
        let inner_w = (rect.w - 12).max(1);
        let mid_y = rect.y + rect.h / 2;
        let half_h = (rect.h / 2 - 8) as f32;
        let bins = buffer.peaks.len();
        if bins == 0 {
            return;
        }

        let start_px = (cfg.trim_start * inner_w as f32).round() as i32;
        let end_px = (cfg.trim_end * inner_w as f32).round() as i32;

        for dx in 0..inner_w {
            let bin_idx =
                (usize::try_from(dx).unwrap_or(0) * bins) / usize::try_from(inner_w).unwrap_or(1);
            let (min_v, max_v) = buffer.peaks[bin_idx.min(bins - 1)];
            let y_top = mid_y - (max_v * half_h).round() as i32;
            let y_bot = mid_y - (min_v * half_h).round() as i32;
            let bar_h = (y_bot - y_top).max(1);
            let col = if dx < start_px || dx > end_px {
                blend_rgb(color, COLOR_RECESS, 55)
            } else {
                color
            };
            fb.fill_rect(Rect::new(inner_x + dx, y_top, 1, bar_h), col);
        }

        // Trim handle lines and top grip tabs
        let sx = inner_x + start_px.clamp(0, inner_w - 1);
        let ex = inner_x + end_px.clamp(0, inner_w - 1);
        fb.fill_rect(Rect::new(sx, rect.y + 2, 2, rect.h - 4), COLOR_TEXT);
        fb.fill_rect(Rect::new(sx, rect.y + 2, 8, 10), COLOR_TEXT);
        fb.fill_rect(Rect::new(ex - 1, rect.y + 2, 2, rect.h - 4), COLOR_TEXT);
        fb.fill_rect(Rect::new(ex - 7, rect.y + 2, 8, 10), COLOR_TEXT);
    }

    fn render_adsr_curve(&self, fb: &mut Framebuffer, rect: Rect, cfg: PadConfig, color: u32) {
        let (x0, base_y, peak_y, ax, dx, sx, rx, sy) = adsr_curve_points(rect, cfg);

        fb.draw_line(x0, base_y, ax, peak_y, color);
        fb.draw_line(ax, peak_y, dx, sy, color);
        fb.draw_line(dx, sy, sx, sy, color);
        fb.draw_line(sx, sy, rx, base_y, color);

        fb.fill_circle(ax, peak_y, 4, COLOR_TEXT);
        fb.fill_circle(dx, sy, 4, COLOR_TEXT);
        fb.fill_circle(rx, base_y, 4, COLOR_TEXT);
    }

    fn render_layers_and_piano(&self, fb: &mut Framebuffer) {
        // Section header + octave shift buttons
        fb.draw_text(20, 410, "Layers", COLOR_TEXT_MUTED, 1);
        draw_button(fb, self.oct_down_rect(), "< Oct", false, COLOR_TEXT);
        draw_button(fb, self.oct_up_rect(), "Oct >", false, COLOR_TEXT);

        // Stacked overlapping key-region bars
        let lanes_rect = self.lanes_rect();
        fb.fill_rounded_rect(lanes_rect, 6, COLOR_RECESS);
        fb.stroke_rounded_rect(lanes_rect, 6, 1, COLOR_SEAM);

        let bars = self.compute_zone_bars();
        if bars.is_empty() {
            fb.draw_text_centered(
                lanes_rect,
                "Load a WAV to map key regions",
                COLOR_TEXT_MUTED,
                1,
            );
        } else {
            for bar in bars {
                let pad = &self.pads[bar.pad_idx];
                let pad_color = PAD_COLORS[bar.pad_idx];
                let is_selected = bar.pad_idx == self.selected_pad;
                let fill = if pad.config.muted {
                    blend_rgb(pad_color, COLOR_RECESS, 80)
                } else if is_selected {
                    pad_color
                } else {
                    blend_rgb(pad_color, COLOR_RECESS, 200)
                };

                fb.fill_rounded_rect(bar.bar_rect, 4, fill);
                if is_selected {
                    fb.stroke_rounded_rect(bar.bar_rect, 4, 1, COLOR_TEXT);
                }

                // Sample name only (no range text)
                if bar.bar_rect.w >= 26 {
                    let max_chars = usize::try_from((bar.bar_rect.w - 14) / 6).unwrap_or(0);
                    let label: String = pad.name.chars().take(max_chars).collect();
                    let text_col = if pad.config.muted {
                        COLOR_TEXT_MUTED
                    } else {
                        COLOR_TEXT_DARK
                    };
                    fb.draw_text(
                        bar.bar_rect.x + 8,
                        bar.bar_rect.y + (bar.bar_rect.h - 7) / 2,
                        &label,
                        text_col,
                        1,
                    );
                }

                // Root note marker diamond if visible inside the bar
                let view_end = self.view_base_note + PIANO_NOTE_COUNT - 1;
                if pad.config.root_note >= self.view_base_note && pad.config.root_note <= view_end {
                    let root_rect = self.piano_key_rect(pad.config.root_note);
                    let pin_x = (root_rect.x + root_rect.w / 2)
                        .clamp(bar.bar_rect.x + 5, bar.bar_rect.x + bar.bar_rect.w - 5);
                    let pin_y = bar.bar_rect.y + bar.bar_rect.h / 2;
                    fb.fill_circle(pin_x, pin_y, 3, COLOR_TEXT);
                }
            }
        }

        // 4-octave piano keyboard
        let piano = self.piano_rect();
        fb.fill_rect(piano, COLOR_RECESS);
        let active_color = PAD_COLORS[self.selected_pad];

        for offset in 0..PIANO_NOTE_COUNT {
            let midi = self.view_base_note + offset;
            if is_black_key(midi) {
                continue;
            }
            let r = self.piano_key_rect(midi);
            let is_pressed = self.pressed_note == Some(midi);
            let fill = if is_pressed {
                blend_rgb(active_color, COLOR_WHITE_KEY, 165)
            } else {
                COLOR_WHITE_KEY
            };
            fb.fill_rect(r, fill);
            fb.fill_rect(
                Rect::new(r.x + r.w - 1, r.y, 1, r.h),
                COLOR_WHITE_KEY_BORDER,
            );

            self.render_key_layer_dots(fb, r, midi, false);

            if midi % 12 == 0 {
                let lbl = note_name(midi);
                fb.draw_text_centered(
                    Rect::new(r.x, r.y + r.h - 16, r.w, 12),
                    &lbl,
                    0x0065_6C78,
                    1,
                );
            }
        }

        for offset in 0..PIANO_NOTE_COUNT {
            let midi = self.view_base_note + offset;
            if !is_black_key(midi) {
                continue;
            }
            let r = self.piano_key_rect(midi);
            let is_pressed = self.pressed_note == Some(midi);
            let fill = if is_pressed {
                active_color
            } else {
                COLOR_BLACK_KEY
            };
            fb.fill_rounded_rect(r, 3, fill);
            self.render_key_layer_dots(fb, r, midi, true);
        }
    }

    fn render_key_layer_dots(&self, fb: &mut Framebuffer, key_rect: Rect, midi: i16, black: bool) {
        let mut dot_colors = [0u32; NUM_PADS];
        let mut count = 0;
        for (idx, pad) in self.pads.iter().enumerate() {
            if pad.buffer.is_some()
                && !pad.config.muted
                && midi >= pad.config.low_note
                && midi <= pad.config.high_note
            {
                dot_colors[count] = PAD_COLORS[idx];
                count += 1;
            }
        }
        if count == 0 {
            return;
        }
        let dot_size = 4;
        let gap = 2;
        let total_w = i32::try_from(count).unwrap_or(0) * (dot_size + gap) - gap;
        let start_x = key_rect.x + (key_rect.w - total_w) / 2;
        let y = if black {
            key_rect.y + key_rect.h - 9
        } else {
            key_rect.y + 5
        };
        for (i, &col) in dot_colors.iter().take(count).enumerate() {
            let x = start_x + i32::try_from(i).unwrap_or(0) * (dot_size + gap);
            fb.fill_rect(Rect::new(x, y, dot_size, dot_size), col);
        }
    }

    // ========================================================================
    // Drag updates
    // ========================================================================

    fn update_fader_from_y(&mut self, idx: usize, y: i32) {
        let track = self.fader_track_rect(idx);
        let norm = (1.0 - (y - track.y) as f32 / track.h as f32).clamp(0.0, 1.0);
        self.update_selected_config(|c| match idx {
            0 => c.attack_ms = (norm * 2000.0).round(),
            1 => c.decay_ms = (5.0 + norm * 2995.0).round(),
            2 => c.sustain = norm,
            3 => c.release_ms = (5.0 + norm * 3995.0).round(),
            _ => c.gain = norm * 1.5,
        });
    }

    fn update_pan_from_x(&mut self, x: i32) {
        let track = self.pan_track_rect();
        let norm = ((x - track.x) as f32 / track.w.max(1) as f32).clamp(0.0, 1.0);
        let mut pan = norm * 2.0 - 1.0;
        if pan.abs() < 0.04 {
            pan = 0.0;
        }
        self.update_selected_config(|c| c.pan = pan);
    }

    fn update_trim_from_x(&mut self, handle: TrimHandle, x: i32) {
        let wave = self.waveform_rect();
        let inner_x = wave.x + 6;
        let inner_w = (wave.w - 12).max(1) as f32;
        let norm = ((x - inner_x) as f32 / inner_w).clamp(0.0, 1.0);
        self.update_selected_config(|c| match handle {
            TrimHandle::Start => c.trim_start = norm.min(c.trim_end - 0.02).max(0.0),
            TrimHandle::End => c.trim_end = norm.max(c.trim_start + 0.02).min(1.0),
        });
    }

    fn nearest_adsr_handle(&self, rect: Rect, x: i32, y: i32) -> AdsrHandle {
        let (_, base_y, peak_y, ax, dx, _, rx, sy) =
            adsr_curve_points(rect, self.pads[self.selected_pad].config);
        let d_a = (x - ax).pow(2) + (y - peak_y).pow(2);
        let d_d = (x - dx).pow(2) + (y - sy).pow(2);
        let d_r = (x - rx).pow(2) + (y - base_y).pow(2);
        if d_a <= d_d && d_a <= d_r {
            AdsrHandle::Attack
        } else if d_d <= d_r {
            AdsrHandle::DecaySustain
        } else {
            AdsrHandle::Release
        }
    }

    fn update_adsr_from_xy(&mut self, handle: AdsrHandle, x: i32, y: i32) {
        let rect = self.adsr_rect();
        let pad_x = 10;
        let pad_y = 8;
        let inner_w = (rect.w - 2 * pad_x).max(1) as f32;
        let inner_h = (rect.h - 2 * pad_y).max(1) as f32;
        let cfg = self.pads[self.selected_pad].config;
        let (x0, _, _, ax, _, sx, _, _) = adsr_curve_points(rect, cfg);

        match handle {
            AdsrHandle::Attack => {
                let norm = ((x - x0) as f32 / (inner_w * 0.30)).clamp(0.0, 1.0);
                self.update_selected_config(|c| c.attack_ms = (norm * 2000.0).round());
            }
            AdsrHandle::DecaySustain => {
                let d_norm = ((x - ax) as f32 / (inner_w * 0.30)).clamp(0.0, 1.0);
                let s_norm = (1.0 - (y - (rect.y + pad_y)) as f32 / inner_h).clamp(0.0, 1.0);
                self.update_selected_config(|c| {
                    c.decay_ms = (5.0 + d_norm * 2995.0).round();
                    c.sustain = s_norm;
                });
            }
            AdsrHandle::Release => {
                let r_norm = ((x - sx) as f32 / (inner_w * 0.24)).clamp(0.0, 1.0);
                self.update_selected_config(|c| c.release_ms = (5.0 + r_norm * 3995.0).round());
            }
        }
    }

    fn update_zone_from_x(&mut self, pad_idx: usize, mode: ZoneDragMode, x: i32) {
        let cur_note = self.x_to_midi_note(x);
        let apply = |c: &mut PadConfig| match mode {
            ZoneDragMode::Left => {
                c.low_note = cur_note.clamp(0, c.high_note);
            }
            ZoneDragMode::Right => {
                c.high_note = cur_note.clamp(c.low_note, 127);
            }
            ZoneDragMode::Move {
                start_note,
                orig_low,
                orig_high,
                orig_root,
            } => {
                let delta = cur_note - start_note;
                let span = orig_high - orig_low;
                let next_low = (orig_low + delta).clamp(0, 127 - span);
                let actual = next_low - orig_low;
                c.low_note = next_low;
                c.high_note = orig_high + actual;
                c.root_note = (orig_root + actual).clamp(0, 127);
            }
        };
        apply(&mut self.pads[pad_idx].config);
        self.bridge.update_pad_config(pad_idx, apply);
    }

    // ========================================================================
    // Layout geometry
    // ========================================================================

    fn stop_all_btn_rect(&self) -> Rect {
        Rect::new(self.width - 92, 10, 72, 24)
    }

    fn clear_all_btn_rect(&self) -> Rect {
        Rect::new(260, 52, 52, 20)
    }

    fn rec_btn_rect(&self) -> Rect {
        Rect::new(self.width - 284, 51, 60, 22)
    }

    fn load_btn_rect(&self) -> Rect {
        Rect::new(self.width - 216, 51, 60, 22)
    }

    fn play_btn_rect(&self) -> Rect {
        Rect::new(self.width - 148, 51, 60, 22)
    }

    fn clear_pad_btn_rect(&self) -> Rect {
        Rect::new(self.width - 80, 51, 60, 22)
    }

    fn pad_rect(&self, idx: usize) -> Rect {
        let col = i32::try_from(idx % 2).unwrap_or(0);
        let row = i32::try_from(idx / 2).unwrap_or(0);
        let w = 140;
        let h = 66;
        let gap = 12;
        Rect::new(20 + col * (w + gap), 82 + row * (h + gap), w, h)
    }

    fn waveform_rect(&self) -> Rect {
        Rect::new(352, 82, self.width - 372, 96)
    }

    fn adsr_rect(&self) -> Rect {
        Rect::new(352, 192, 338, 62)
    }

    fn fader_track_rect(&self, idx: usize) -> Rect {
        if idx < 4 {
            let i = i32::try_from(idx).unwrap_or(0);
            Rect::new(382 + i * 84, 276, 24, 88)
        } else {
            Rect::new(724, 212, 28, 152)
        }
    }

    fn fader_hit_rect(&self, idx: usize) -> Rect {
        let t = self.fader_track_rect(idx);
        Rect::new(t.x - 10, t.y - 6, t.w + 20, t.h + 12)
    }

    fn stepper_box_rect(&self, col: usize) -> Rect {
        let i = i32::try_from(col).unwrap_or(0);
        Rect::new(792 + i * 71, 210, 65, 24)
    }

    fn stepper_button_rects(&self, col: usize) -> (Rect, Rect) {
        let b = self.stepper_box_rect(col);
        (
            Rect::new(b.x, b.y, 18, b.h),
            Rect::new(b.x + b.w - 18, b.y, 18, b.h),
        )
    }

    fn pitch_toggle_rect(&self) -> Rect {
        Rect::new(792, 254, 100, 26)
    }

    fn oneshot_toggle_rect(&self) -> Rect {
        Rect::new(900, 254, 100, 26)
    }

    fn mute_toggle_rect(&self) -> Rect {
        Rect::new(792, 288, 100, 26)
    }

    fn pan_track_rect(&self) -> Rect {
        Rect::new(824, 344, 134, 16)
    }

    fn pan_hit_rect(&self) -> Rect {
        let r = self.pan_track_rect();
        Rect::new(r.x - 4, r.y - 6, r.w + 8, r.h + 12)
    }

    fn oct_down_rect(&self) -> Rect {
        Rect::new(self.width - 132, 403, 52, 21)
    }

    fn oct_up_rect(&self) -> Rect {
        Rect::new(self.width - 72, 403, 52, 21)
    }

    fn lanes_rect(&self) -> Rect {
        Rect::new(20, 430, self.width - 40, 84)
    }

    fn piano_rect(&self) -> Rect {
        Rect::new(20, 514, self.width - 40, self.height - 530)
    }

    fn compute_zone_bars(&self) -> Vec<ZoneBarLayout> {
        let lanes = self.lanes_rect();
        let loaded: Vec<usize> = self
            .pads
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.buffer.is_some().then_some(i))
            .collect();
        if loaded.is_empty() {
            return Vec::new();
        }

        let count = i32::try_from(loaded.len()).unwrap_or(1);
        let pad_v = 4;
        let gap = 2;
        let avail_h = (lanes.h - pad_v * 2 - gap * (count - 1)).max(count * 8);
        let lane_h = (avail_h / count).clamp(8, 20);

        let view_start = self.view_base_note;
        let view_end = view_start + PIANO_NOTE_COUNT - 1;
        let mut out = Vec::with_capacity(loaded.len());

        for (row, &pad_idx) in loaded.iter().enumerate() {
            let cfg = self.pads[pad_idx].config;
            if cfg.high_note < view_start || cfg.low_note > view_end {
                continue;
            }
            let clamped_low = cfg.low_note.clamp(view_start, view_end);
            let clamped_high = cfg.high_note.clamp(view_start, view_end);
            let low_r = self.piano_key_rect(clamped_low);
            let high_r = self.piano_key_rect(clamped_high);
            let x0 = low_r.x;
            let x1 = (high_r.x + high_r.w).max(x0 + 10);
            let y = lanes.y + pad_v + i32::try_from(row).unwrap_or(0) * (lane_h + gap);

            out.push(ZoneBarLayout {
                pad_idx,
                bar_rect: Rect::new(x0, y, x1 - x0, lane_h),
            });
        }
        out
    }

    fn fader_norm(&self, idx: usize) -> f32 {
        let c = self.pads[self.selected_pad].config;
        match idx {
            0 => (c.attack_ms / 2000.0).clamp(0.0, 1.0),
            1 => ((c.decay_ms - 5.0) / 2995.0).clamp(0.0, 1.0),
            2 => c.sustain.clamp(0.0, 1.0),
            3 => ((c.release_ms - 5.0) / 3995.0).clamp(0.0, 1.0),
            _ => (c.gain / 1.5).clamp(0.0, 1.0),
        }
    }

    fn fader_text(&self, idx: usize) -> String {
        let c = self.pads[self.selected_pad].config;
        match idx {
            0 => format_ms(c.attack_ms),
            1 => format_ms(c.decay_ms),
            2 => format!("{}%", (c.sustain * 100.0).round() as i32),
            3 => format_ms(c.release_ms),
            _ => format!("{}%", (c.gain * 100.0).round() as i32),
        }
    }

    fn piano_key_rect(&self, midi: i16) -> Rect {
        let piano = self.piano_rect();
        let total_whites = 29;
        let white_idx = white_key_index_from_base(self.view_base_note, midi);

        if !is_black_key(midi) {
            let x0 = piano.x + (white_idx * piano.w) / total_whites;
            let x1 = piano.x + ((white_idx + 1) * piano.w) / total_whites;
            Rect::new(x0, piano.y, (x1 - x0).max(1), piano.h)
        } else {
            let boundary_x = piano.x + (white_idx * piano.w) / total_whites;
            let white_w = piano.w / total_whites;
            let black_w = (white_w * 64) / 100;
            let black_h = (piano.h * 62) / 100;
            Rect::new(boundary_x - black_w / 2, piano.y, black_w, black_h)
        }
    }

    fn x_to_midi_note(&self, x: i32) -> i16 {
        let mut best_note = self.view_base_note;
        let mut best_dist = i32::MAX;
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = self.view_base_note + offset;
            let r = self.piano_key_rect(midi);
            let center = r.x + r.w / 2;
            let dist = (x - center).abs();
            if dist < best_dist {
                best_dist = dist;
                best_note = midi;
            }
        }
        best_note
    }

    fn render_recording_meter(&self, fb: &mut Framebuffer, rect: Rect) {
        let mid_y = rect.y + rect.h / 2;
        fb.fill_circle(rect.x + 26, mid_y, 5, COLOR_REC_BRIGHT);
        fb.draw_text(rect.x + 38, mid_y - 4, "Recording", COLOR_REC_BRIGHT, 1);

        let meter_x = rect.x + 116;
        let meter_w = (rect.w - 190).max(80);
        let meter_rect = Rect::new(meter_x, mid_y - 7, meter_w, 14);
        fb.fill_rounded_rect(meter_rect, 4, COLOR_PANEL);
        fb.stroke_rounded_rect(meter_rect, 4, 1, COLOR_SEAM);

        let peak = self.bridge.input_peak();
        let fill_w = ((meter_rect.w - 2) as f32 * peak).round() as i32;
        if fill_w > 0 {
            fb.fill_rounded_rect(
                Rect::new(meter_rect.x + 1, meter_rect.y + 1, fill_w, meter_rect.h - 2),
                3,
                COLOR_REC_BRIGHT,
            );
        }

        let secs = self.rec_left.len() as f32 / self.bridge.sample_rate() as f32;
        let time_str = format!("{secs:.1}s");
        fb.draw_text(meter_x + meter_w + 12, mid_y - 4, &time_str, COLOR_TEXT, 1);
    }

    fn hit_test_pad(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.pads.len()).find(|&idx| self.pad_rect(idx).contains(x, y))
    }

    fn hit_test_piano(&self, x: i32, y: i32) -> Option<i16> {
        if !self.piano_rect().contains(x, y) {
            return None;
        }
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = self.view_base_note + offset;
            if is_black_key(midi) && self.piano_key_rect(midi).contains(x, y) {
                return Some(midi);
            }
        }
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = self.view_base_note + offset;
            if !is_black_key(midi) && self.piano_key_rect(midi).contains(x, y) {
                return Some(midi);
            }
        }
        None
    }
}

#[cfg(any(target_os = "windows", test))]
fn draw_rec_button(fb: &mut Framebuffer, rect: Rect, recording: bool) {
    let bg = if recording {
        COLOR_REC_BRIGHT
    } else {
        blend_rgb(COLOR_REC_SOFT, COLOR_RECESS, 70)
    };
    let border = if recording {
        COLOR_REC_BRIGHT
    } else {
        COLOR_REC_SOFT
    };
    fb.fill_rounded_rect(rect, 5, bg);
    fb.stroke_rounded_rect(rect, 5, 1, border);
    let dot_col = if recording {
        COLOR_TEXT
    } else {
        COLOR_REC_BRIGHT
    };
    fb.fill_circle(rect.x + 13, rect.y + rect.h / 2, 3, dot_col);
    fb.draw_text(rect.x + 23, rect.y + (rect.h - 7) / 2, "Rec", COLOR_TEXT, 1);
}

#[cfg(any(target_os = "windows", test))]
fn draw_button(fb: &mut Framebuffer, rect: Rect, label: &str, active: bool, accent: u32) {
    let bg = if active {
        blend_rgb(accent, COLOR_RECESS, 180)
    } else {
        COLOR_RAISED
    };
    fb.fill_rounded_rect(rect, 5, bg);
    fb.stroke_rounded_rect(rect, 5, 1, COLOR_SEAM);
    let text_col = if active { COLOR_TEXT_DARK } else { COLOR_TEXT };
    fb.draw_text_centered(rect, label, text_col, 1);
}

#[cfg(any(target_os = "windows", test))]
fn draw_toggle_pill(fb: &mut Framebuffer, rect: Rect, label: &str, on: bool, accent: u32) {
    let bg = if on {
        blend_rgb(accent, COLOR_RECESS, 55)
    } else {
        COLOR_RECESS
    };
    let border = if on { accent } else { COLOR_SEAM };
    fb.fill_rounded_rect(rect, 6, bg);
    fb.stroke_rounded_rect(rect, 6, 1, border);
    let dot_col = if on { accent } else { COLOR_SEAM };
    fb.fill_circle(rect.x + 12, rect.y + rect.h / 2, 3, dot_col);
    fb.draw_text(
        rect.x + 22,
        rect.y + (rect.h - 7) / 2,
        label,
        if on { COLOR_TEXT } else { COLOR_TEXT_MUTED },
        1,
    );
}

#[cfg(any(target_os = "windows", test))]
fn adsr_curve_points(rect: Rect, cfg: PadConfig) -> (i32, i32, i32, i32, i32, i32, i32, i32) {
    let pad_x = 10;
    let pad_y = 8;
    let inner_w = (rect.w - 2 * pad_x) as f32;
    let inner_h = (rect.h - 2 * pad_y) as f32;

    let x0 = rect.x + pad_x;
    let base_y = rect.y + rect.h - pad_y;
    let peak_y = rect.y + pad_y;

    let a_norm = (cfg.attack_ms / 2000.0).clamp(0.0, 1.0);
    let d_norm = (cfg.decay_ms / 3000.0).clamp(0.0, 1.0);
    let r_norm = (cfg.release_ms / 4000.0).clamp(0.0, 1.0);
    let s_norm = cfg.sustain.clamp(0.0, 1.0);

    let ax = x0 + (a_norm * inner_w * 0.30).round() as i32;
    let dx = ax + (d_norm * inner_w * 0.30).round() as i32;
    let sx = dx + (inner_w * 0.16).round() as i32;
    let rx = sx + (r_norm * inner_w * 0.24).round() as i32;
    let sy = base_y - (s_norm * inner_h).round() as i32;

    (x0, base_y, peak_y, ax, dx, sx, rx, sy)
}

#[cfg(any(target_os = "windows", test))]
fn format_ms(ms: f32) -> String {
    if ms >= 1000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!("{}ms", ms.round() as i32)
    }
}

#[cfg(any(target_os = "windows", test))]
fn format_pan(pan: f32) -> String {
    if pan.abs() < 0.03 {
        String::from("C")
    } else {
        let pct = (pan.abs() * 100.0).round() as i32;
        if pan < 0.0 {
            format!("L{pct}")
        } else {
            format!("R{pct}")
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn note_name(midi: i16) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let idx = usize::try_from(midi.rem_euclid(12)).unwrap_or(0);
    let oct = midi.div_euclid(12) - 1;
    format!("{}{}", NAMES[idx], oct)
}

#[cfg(any(target_os = "windows", test))]
const fn is_black_key(midi: i16) -> bool {
    matches!(midi.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

#[cfg(any(target_os = "windows", test))]
fn white_key_index_from_base(base: i16, midi: i16) -> i32 {
    let mut count = 0;
    for n in base..midi {
        if !is_black_key(n) {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_free_bridge_round_trips_all_event_kinds() {
        let bridge = SharedAudioBridge::new();
        bridge.push_note_on(60, 1.0);
        bridge.push_note_off(60);
        bridge.push_pad_on(2, 0.5);
        bridge.push_pad_off(2);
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
            Some(UiNoteEvent::PadOn { pad_idx: 2, .. })
        ));
        assert_eq!(
            bridge.pop_note_event(),
            Some(UiNoteEvent::PadOff { pad_idx: 2 })
        );
        assert_eq!(bridge.pop_note_event(), Some(UiNoteEvent::AllNotesOff));
        assert_eq!(bridge.pop_note_event(), None);
    }

    #[test]
    fn stage3_controls_toggles_zones_and_load_button_work() {
        let bridge = Arc::new(SharedAudioBridge::new());
        let mut ui = SamplerUi::new(Arc::clone(&bridge));
        ui.resize(VIEW_WIDTH, VIEW_HEIGHT);
        let mut fb = Framebuffer::new(VIEW_WIDTH as usize, VIEW_HEIGHT as usize);

        // Clicking Load requests the native Win32 file dialog.
        let load_rect = ui.load_btn_rect();
        let res = ui.on_mouse_down(load_rect.x + 5, load_rect.y + 5, false, false);
        assert!(res.open_file_dialog);

        // Toggling Pitch track flips pad 0's pitch_track setting.
        let pitch_rect = ui.pitch_toggle_rect();
        assert!(
            ui.on_mouse_down(pitch_rect.x + 5, pitch_rect.y + 5, false, false)
                .dirty
        );
        assert!(!bridge.snapshot_pads()[0].config.pitch_track);

        // Dragging right edge of zone bar changes pad 0's high_note.
        let bars = ui.compute_zone_bars();
        assert_eq!(bars.len(), 1);
        let bar = bars[0].bar_rect;
        assert!(
            ui.on_mouse_down(bar.x + bar.w - 2, bar.y + 4, false, false)
                .dirty
        );
        assert!(ui.on_mouse_move(bar.x + bar.w + 80, bar.y + 4, false));
        assert!(ui.on_mouse_up());
        assert!(bridge.snapshot_pads()[0].config.high_note > 72);

        // Shift-clicking a piano key updates root_note.
        let c4_rect = ui.piano_key_rect(60);
        assert!(
            ui.on_mouse_down(c4_rect.x + 4, c4_rect.y + c4_rect.h - 10, false, true)
                .dirty
        );
        assert_eq!(bridge.snapshot_pads()[0].config.root_note, 60);

        // Clear pad & load error path stay safe.
        assert!(ui.load_file_into_selected_pad("/nonexistent/sample.wav"));
        assert!(ui.on_file_dropped(40, 100, "/nonexistent/sample.wav"));
        assert!(ui.set_ctrl_held(true));

        ui.render(&mut fb);
        assert!(fb.pixels().contains(&PAD_COLORS[0]));
    }

    #[test]
    fn ctrl_hold_recording_captures_sidechain_audio_onto_pad() {
        let bridge = Arc::new(SharedAudioBridge::new());
        bridge.set_sample_rate(48_000.0);
        let mut ui = SamplerUi::new(Arc::clone(&bridge));
        let mut fb = Framebuffer::new(VIEW_WIDTH as usize, VIEW_HEIGHT as usize);

        // Ctrl+press Pad 2 (index 1) starts recording.
        let pad2 = ui.pad_rect(1);
        assert!(
            ui.on_mouse_down(pad2.x + 10, pad2.y + 10, true, false)
                .dirty
        );
        assert!(bridge.is_recording());

        // Simulate audio thread pushing stereo sidechain frames while held.
        for _ in 0..256 {
            bridge.push_capture_frame(0.5, -0.5);
        }
        bridge.update_input_peak(0.5);
        assert!(ui.on_timer(true));
        ui.render(&mut fb);

        // Releasing mouse commits recorded SampleBuffer onto Pad 2.
        assert!(ui.on_mouse_up());
        assert!(!bridge.is_recording());

        let snap = bridge.snapshot_pads();
        assert_eq!(snap[1].name, "Rec 2");
        assert!(snap[1].is_recorded);
        let rec_buf = snap[1].buffer.as_ref().expect("recorded buffer committed");
        assert_eq!(rec_buf.len(), 256);
        assert!((rec_buf.left[0] - 0.5).abs() < 1e-6);
    }
}
