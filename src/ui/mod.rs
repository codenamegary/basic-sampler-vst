//! Slint-backed sampler UI state, callbacks, and desktop preview entry points.

mod platform;
mod plots;
mod surface;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::bridge::SharedAudioBridge;
use crate::sampler::{NUM_PADS, PadConfig, PadState};

pub(crate) use platform::UiCursor;
pub(crate) use surface::ViewSurface;

pub(crate) const VIEW_WIDTH: i32 = 1020;
pub(crate) const VIEW_HEIGHT: i32 = 640;

pub(super) const SIDECHAIN_HELP_URL: &str =
    "https://github.com/codenamegary/basic-sampler-vst/wiki/Recording-Samples-with-Sidechain";

const PIANO_NOTE_COUNT: i16 = 49; // 4 full octaves inclusive
const MAX_RECORD_SECONDS: usize = 60;
const TOTAL_WHITE_KEYS: f32 = 29.0;
// 6 ticks at 40ms = 240ms half-period -> 480ms full blink cycle (~2.08 Hz)
const REC_BLINK_HALF_PERIOD_TICKS: u32 = 6;

pub(super) const PAD_COLORS: [u32; NUM_PADS] = [
    0x00E6_8A3E, // Warm ochre
    0x004B_8FD6, // Cobalt
    0x004F_A678, // Sage
    0x00D9_5B52, // Vermilion
    0x00C9_AC3E, // Brass
    0x0089_6FD4, // Iris
    0x003D_9E9B, // Teal
    0x00CC_6694, // Rose
];

#[allow(clippy::all)]
mod generated {
    slint::include_modules!();
}

#[cfg(any(feature = "preview", test))]
pub(super) use generated::AudioDeviceData;
pub(super) use generated::{PadData, PianoKeyData, PresetData, SamplerWindow, ZoneBarData};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiMouseResult {
    pub(crate) dirty: bool,
    pub(crate) open_file_dialog: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AdsrHandle {
    Attack,
    DecaySustain,
    Release,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZoneDragMode {
    Left,
    Right,
    Move,
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ZoneCursorMode {
    Default = 0,
    Resize = 1,
    Grab = 2,
    Grabbing = 3,
}

impl ZoneCursorMode {
    const fn as_i32(self) -> i32 {
        self as i32
    }

    const fn from_hover(hit: Option<(usize, ZoneDragMode)>) -> Self {
        match hit {
            None => Self::Default,
            Some((_, ZoneDragMode::Left | ZoneDragMode::Right)) => Self::Resize,
            Some((_, ZoneDragMode::Move)) => Self::Grab,
        }
    }

    const fn to_ui_cursor(self) -> UiCursor {
        match self {
            Self::Default => UiCursor::Default,
            Self::Resize => UiCursor::EwResize,
            Self::Grab => UiCursor::Grab,
            Self::Grabbing => UiCursor::Grabbing,
        }
    }
}

#[derive(Clone, Copy)]
struct ZoneSlot {
    pad_idx: usize,
    row: usize,
    x_norm: f32,
    w_norm: f32,
    root_norm: f32,
}

#[derive(Clone, Copy)]
struct ZoneDragOrigin {
    pad_idx: usize,
    mode: ZoneDragMode,
    start_note: i16,
    orig_low: i16,
    orig_high: i16,
    orig_root: i16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PresetEditMode {
    SaveAs,
    Rename(usize),
}

#[derive(Clone, Copy)]
struct RecordingSession {
    pad_idx: usize,
    blink_ticks: u32,
}

impl RecordingSession {
    const fn start(pad_idx: usize) -> Self {
        Self {
            pad_idx,
            blink_ticks: 0,
        }
    }

    const fn tick(&mut self) {
        self.blink_ticks = self.blink_ticks.wrapping_add(1);
    }

    const fn blink_on(&self) -> bool {
        (self.blink_ticks / REC_BLINK_HALF_PERIOD_TICKS).is_multiple_of(2)
    }
}

type UrlOpener = Rc<dyn Fn(&str)>;

pub(super) enum UrlOpenMode {
    Deferred {
        pending: Option<&'static str>,
    },
    #[cfg(any(feature = "preview", test))]
    Immediate(UrlOpener),
}

pub(super) struct UiState {
    bridge: Arc<SharedAudioBridge>,
    pads: [PadState; NUM_PADS],
    selected_pad: usize,
    playing_pad: Option<usize>,
    recording: Option<RecordingSession>,
    auditioning: bool,
    ctrl_held: bool,
    shift_held: bool,
    view_base_note: i16,
    pressed_note: Option<i16>,
    active_adsr_handle: Option<AdsrHandle>,
    zone_drag: Option<ZoneDragOrigin>,
    zone_cursor_mode: ZoneCursorMode,
    zone_rail_hovered: bool,
    rec_left: Vec<f32>,
    rec_right: Vec<f32>,
    sidechain_active: bool,
    url_open_mode: UrlOpenMode,
    open_file_dialog_requested: bool,
    dirty_waveform: bool,
    dirty_adsr: bool,
    preset_edit_mode: Option<PresetEditMode>,
    pad_model: Rc<VecModel<PadData>>,
    zone_model: Rc<VecModel<ZoneBarData>>,
    piano_model: Rc<VecModel<PianoKeyData>>,
    preset_model: Rc<VecModel<PresetData>>,
}

impl UiState {
    fn new(bridge: Arc<SharedAudioBridge>, url_open_mode: UrlOpenMode) -> Self {
        let pads = bridge.snapshot_pads();
        let sidechain_active = is_sidechain_active(&bridge);
        Self {
            bridge,
            pads,
            selected_pad: 0,
            playing_pad: None,
            recording: None,
            auditioning: false,
            ctrl_held: false,
            shift_held: false,
            view_base_note: 36, // C2
            pressed_note: None,
            active_adsr_handle: None,
            zone_drag: None,
            zone_cursor_mode: ZoneCursorMode::Default,
            zone_rail_hovered: false,
            rec_left: Vec::new(),
            rec_right: Vec::new(),
            sidechain_active,
            url_open_mode,
            open_file_dialog_requested: false,
            dirty_waveform: true,
            dirty_adsr: true,
            preset_edit_mode: None,
            pad_model: Rc::new(VecModel::default()),
            zone_model: Rc::new(VecModel::default()),
            piano_model: Rc::new(VecModel::default()),
            preset_model: Rc::new(VecModel::default()),
        }
    }

    fn update_selected_config(&mut self, f: impl Fn(&mut PadConfig)) {
        let idx = self.selected_pad;
        f(&mut self.pads[idx].config);
        self.bridge.update_pad_config(idx, f);
    }

    fn reload_pads_from_bridge(&mut self) {
        self.pads = self.bridge.snapshot_pads();
        self.playing_pad = None;
        self.auditioning = false;
        self.dirty_waveform = true;
        self.dirty_adsr = true;
    }

    fn sync_preset_window(&self, win: &SamplerWindow) {
        let snap = self.bridge.preset_snapshot();
        win.set_preset_name(SharedString::from(snap.active_name.as_str()));
        win.set_preset_modified(snap.is_modified);
        win.set_preset_is_factory(snap.is_factory);

        let entries = &snap.summaries;
        if self.preset_model.row_count() == entries.len() {
            for (i, entry) in entries.iter().enumerate() {
                self.preset_model.set_row_data(
                    i,
                    PresetData {
                        index: i32::try_from(i).unwrap_or(0),
                        name: SharedString::from(entry.name.as_str()),
                        is_factory: entry.is_factory(),
                        active: i == snap.active_index,
                    },
                );
            }
        } else {
            let items: Vec<PresetData> = entries
                .iter()
                .enumerate()
                .map(|(i, entry)| PresetData {
                    index: i32::try_from(i).unwrap_or(0),
                    name: SharedString::from(entry.name.as_str()),
                    is_factory: entry.is_factory(),
                    active: i == snap.active_index,
                })
                .collect();
            self.preset_model.set_vec(items);
        }
    }

    fn sync_window(&mut self, win: &SamplerWindow) {
        if self.pad_model.row_count() == NUM_PADS {
            for (i, p) in self.pads.iter().enumerate() {
                self.pad_model.set_row_data(i, self.build_pad_data(i, p));
            }
        } else {
            let pad_items: Vec<PadData> = self
                .pads
                .iter()
                .enumerate()
                .map(|(i, p)| self.build_pad_data(i, p))
                .collect();
            self.pad_model.set_vec(pad_items);
        }

        let sel = &self.pads[self.selected_pad];
        let cfg = sel.config;
        let accent_rgb = PAD_COLORS[self.selected_pad];

        let recording_selected = self
            .recording
            .is_some_and(|rec| rec.pad_idx == self.selected_pad);

        win.set_ctrl_armed(self.ctrl_held);
        win.set_recording(self.recording.is_some());
        win.set_recording_blink_on(self.recording.is_some_and(|rec| rec.blink_on()));
        win.set_auditioning(self.auditioning);
        win.set_sidechain_active(self.sidechain_active);

        win.set_selected_pad_name(SharedString::from(sel.name.as_str()));
        win.set_selected_pad_accent(color_from_rgb(accent_rgb));
        win.set_selected_pad_loaded(sel.buffer.is_some() || recording_selected);

        win.set_trim_start(cfg.trim_start);
        win.set_trim_end(cfg.trim_end);

        win.set_attack_norm(norm_from_ms(cfg.attack_ms, 2000.0));
        win.set_decay_norm(norm_from_ms(cfg.decay_ms, 3000.0));
        win.set_sustain_norm(cfg.sustain.clamp(0.0, 1.0));
        win.set_release_norm(norm_from_ms(cfg.release_ms, 4000.0));
        win.set_level_norm(cfg.gain.clamp(0.0, 1.0));
        win.set_pan_norm(((cfg.pan + 1.0) * 0.5).clamp(0.0, 1.0));

        win.set_attack_text(SharedString::from(format_ms(cfg.attack_ms)));
        win.set_decay_text(SharedString::from(format_ms(cfg.decay_ms)));
        win.set_sustain_text(SharedString::from(format!(
            "{}%",
            (cfg.sustain.clamp(0.0, 1.0) * 100.0).round() as i32
        )));
        win.set_release_text(SharedString::from(format_ms(cfg.release_ms)));
        win.set_level_text(SharedString::from(format!(
            "{}%",
            (cfg.gain.clamp(0.0, 1.0) * 100.0).round() as i32
        )));
        win.set_pan_text(SharedString::from(format_pan(cfg.pan)));

        win.set_low_note_text(SharedString::from(note_name(cfg.low_note)));
        win.set_root_note_text(SharedString::from(note_name(cfg.root_note)));
        win.set_high_note_text(SharedString::from(note_name(cfg.high_note)));

        win.set_pitch_track(cfg.pitch_track);
        win.set_one_shot(cfg.one_shot);
        win.set_muted(cfg.muted);

        if self.dirty_waveform {
            let img = if recording_selected {
                plots::render_recording_waveform_image(&self.rec_left, &self.rec_right)
            } else {
                plots::render_waveform_image(sel.buffer.as_deref(), accent_rgb)
            };
            win.set_waveform_image(img);
            self.dirty_waveform = false;
        }

        if self.dirty_adsr {
            win.set_adsr_image(plots::render_adsr_image(cfg, accent_rgb));
            self.dirty_adsr = false;
        }

        self.sync_zone_and_piano_models();
        self.sync_preset_window(win);
    }

    fn sync_adsr_only(&mut self, win: &SamplerWindow) {
        let cfg = self.pads[self.selected_pad].config;
        let accent_rgb = PAD_COLORS[self.selected_pad];
        win.set_preset_modified(self.bridge.is_preset_modified());
        win.set_attack_norm(norm_from_ms(cfg.attack_ms, 2000.0));
        win.set_decay_norm(norm_from_ms(cfg.decay_ms, 3000.0));
        win.set_sustain_norm(cfg.sustain.clamp(0.0, 1.0));
        win.set_release_norm(norm_from_ms(cfg.release_ms, 4000.0));
        win.set_attack_text(SharedString::from(format_ms(cfg.attack_ms)));
        win.set_decay_text(SharedString::from(format_ms(cfg.decay_ms)));
        win.set_sustain_text(SharedString::from(format!(
            "{}%",
            (cfg.sustain.clamp(0.0, 1.0) * 100.0).round() as i32
        )));
        win.set_release_text(SharedString::from(format_ms(cfg.release_ms)));
        if self.dirty_adsr {
            win.set_adsr_image(plots::render_adsr_image(cfg, accent_rgb));
            self.dirty_adsr = false;
        }
    }

    fn sync_zone_and_piano_only(&self, win: &SamplerWindow) {
        let sel = &self.pads[self.selected_pad];
        let cfg = sel.config;
        win.set_preset_modified(self.bridge.is_preset_modified());
        win.set_low_note_text(SharedString::from(note_name(cfg.low_note)));
        win.set_root_note_text(SharedString::from(note_name(cfg.root_note)));
        win.set_high_note_text(SharedString::from(note_name(cfg.high_note)));
        self.sync_zone_and_piano_models();
    }

    fn build_pad_data(&self, idx: usize, p: &PadState) -> PadData {
        PadData {
            index: i32::try_from(idx).unwrap_or(0),
            name: SharedString::from(p.name.as_str()),
            accent: color_from_rgb(PAD_COLORS[idx]),
            loaded: p.buffer.is_some(),
            muted: p.config.muted,
            selected: idx == self.selected_pad,
            playing: self.playing_pad == Some(idx),
            recording: self.recording.is_some_and(|rec| rec.pad_idx == idx),
            low_note_label: SharedString::from(note_name(p.config.low_note)),
            high_note_label: SharedString::from(note_name(p.config.high_note)),
        }
    }

    fn set_zone_cursor_mode(&mut self, win: &SamplerWindow, mode: ZoneCursorMode) {
        if self.zone_cursor_mode != mode {
            self.zone_cursor_mode = mode;
            win.set_zone_cursor_mode(mode.as_i32());
        }
    }

    #[must_use]
    pub(super) fn active_zone_cursor(&self) -> Option<UiCursor> {
        (self.zone_rail_hovered || self.zone_drag.is_some())
            .then_some(self.zone_cursor_mode.to_ui_cursor())
    }

    fn compute_zone_layout(&self) -> (Vec<ZoneSlot>, usize) {
        let base = self.view_base_note;
        let top = base + PIANO_NOTE_COUNT - 1;
        let mut rows: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut layout = Vec::with_capacity(NUM_PADS);

        for (pad_idx, pad) in self.pads.iter().enumerate() {
            if pad.buffer.is_none() {
                continue;
            }
            let cfg = pad.config;
            if cfg.high_note < base || cfg.low_note > top {
                continue;
            }
            let vis_low = cfg.low_note.clamp(base, top);
            let vis_high = cfg.high_note.clamp(base, top);
            let (lx, _) = key_norm_bounds(base, vis_low);
            let (hx, hw) = key_norm_bounds(base, vis_high);
            let x_norm = lx.clamp(0.0, 1.0);
            let w_norm = ((hx + hw) - x_norm).clamp(0.025, 1.0 - x_norm);
            let x_end = x_norm + w_norm;

            // Pack non-overlapping zones onto the first available row so full drumkits stay spacious.
            let gap = 0.003;
            let row = rows
                .iter()
                .position(|intervals| {
                    intervals
                        .iter()
                        .all(|&(a, b)| x_end + gap <= a || x_norm >= b + gap)
                })
                .unwrap_or_else(|| {
                    rows.push(Vec::new());
                    rows.len() - 1
                });
            rows[row].push((x_norm, x_end));

            let root_norm = if cfg.root_note >= base && cfg.root_note <= top {
                let (rx, rw) = key_norm_bounds(base, cfg.root_note);
                let rc = rx + rw * 0.5;
                (rc - x_norm) / w_norm.max(1e-4)
            } else {
                -1.0
            };

            layout.push(ZoneSlot {
                pad_idx,
                row,
                x_norm,
                w_norm,
                root_norm,
            });
        }

        (layout, rows.len().max(1))
    }

    fn hit_test_zone_bar(
        &self,
        nx: f32,
        y_px: f32,
        rail_w: f32,
        rail_h: f32,
    ) -> Option<(usize, ZoneDragMode)> {
        let (layout, row_count) = self.compute_zone_layout();
        let row_h = ((rail_h - 8.0) / (row_count as f32)).clamp(13.0, 22.0);

        for slot in layout {
            let y0 = 4.0 + slot.row as f32 * row_h;
            let y1 = y0 + row_h;
            if y_px < y0 || y_px > y1 {
                continue;
            }
            if nx < slot.x_norm || nx > slot.x_norm + slot.w_norm {
                continue;
            }
            let edge = (12.0 / rail_w.max(1.0)).min(slot.w_norm / 3.0);
            let mode = if nx < slot.x_norm + edge {
                ZoneDragMode::Left
            } else if nx >= slot.x_norm + slot.w_norm - edge {
                ZoneDragMode::Right
            } else {
                ZoneDragMode::Move
            };
            return Some((slot.pad_idx, mode));
        }
        None
    }

    fn sync_zone_and_piano_models(&self) {
        let base = self.view_base_note;
        let (layout, total_rows) = self.compute_zone_layout();
        let row_count = i32::try_from(total_rows).unwrap_or(1);

        let mut zones = Vec::with_capacity(layout.len());
        for slot in layout {
            let pad = &self.pads[slot.pad_idx];
            zones.push(ZoneBarData {
                pad_index: i32::try_from(slot.pad_idx).unwrap_or(0),
                label: SharedString::from(format!("{}: {}", slot.pad_idx + 1, pad.name)),
                accent: color_from_rgb(PAD_COLORS[slot.pad_idx]),
                selected: slot.pad_idx == self.selected_pad,
                x_norm: slot.x_norm,
                w_norm: slot.w_norm,
                root_norm: slot.root_norm,
                row: i32::try_from(slot.row).unwrap_or(0),
                row_count,
            });
        }
        if self.zone_model.row_count() == zones.len() {
            for (i, bar) in zones.into_iter().enumerate() {
                self.zone_model.set_row_data(i, bar);
            }
        } else {
            self.zone_model.set_vec(zones);
        }

        let sel_cfg = self.pads[self.selected_pad].config;
        let piano_len = usize::try_from(PIANO_NOTE_COUNT).unwrap_or(49);
        let in_place = self.piano_model.row_count() == piano_len;
        let mut keys = if in_place {
            Vec::new()
        } else {
            Vec::with_capacity(piano_len)
        };
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = base + offset;
            let (x_norm, w_norm) = key_norm_bounds(base, midi);
            let is_black = is_black_key(midi);
            let label = if !is_black && midi.rem_euclid(12) == 0 {
                SharedString::from(note_name(midi))
            } else {
                SharedString::default()
            };
            let key = PianoKeyData {
                midi_note: i32::from(midi),
                is_black,
                label,
                x_norm,
                w_norm,
                pressed: self.pressed_note == Some(midi),
                in_zone: midi >= sel_cfg.low_note && midi <= sel_cfg.high_note,
                is_root: midi == sel_cfg.root_note,
            };
            if in_place {
                if let Ok(idx) = usize::try_from(offset) {
                    self.piano_model.set_row_data(idx, key);
                }
            } else {
                keys.push(key);
            }
        }
        if !in_place {
            self.piano_model.set_vec(keys);
        }
    }

    fn begin_recording(&mut self, pad_idx: usize) {
        self.selected_pad = pad_idx;
        self.rec_left.clear();
        self.rec_right.clear();
        self.recording = Some(RecordingSession::start(pad_idx));
        self.bridge.start_recording();
        self.dirty_waveform = true;
        self.dirty_adsr = true;
    }

    fn finish_recording(&mut self) {
        let Some(rec) = self.recording.take() else {
            return;
        };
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

        if !left.is_empty() && peak >= 1e-6 {
            self.bridge
                .commit_recorded_pad(rec.pad_idx, sr, left, right);
            self.pads = self.bridge.snapshot_pads();
        }
        self.dirty_waveform = true;
        self.dirty_adsr = true;
    }

    pub(super) fn load_file_into_pad(&mut self, target_pad: usize, path: &str) {
        let pad_idx = target_pad.min(NUM_PADS - 1);
        self.selected_pad = pad_idx;
        if self.bridge.load_pad_wav(pad_idx, path).is_ok() {
            self.pads = self.bridge.snapshot_pads();
        }
        self.dirty_waveform = true;
        self.dirty_adsr = true;
    }

    pub(super) fn on_timer(&mut self, ctrl_held: bool) -> bool {
        let mut changed = false;
        if self.ctrl_held != ctrl_held {
            self.ctrl_held = ctrl_held;
            changed = true;
        }
        let sc_active = is_sidechain_active(&self.bridge);
        if self.sidechain_active != sc_active {
            self.sidechain_active = sc_active;
            changed = true;
        }
        if let Some(rec) = &mut self.recording {
            let sr = self.bridge.sample_rate();
            let max_frames = usize::try_from(sr).unwrap_or(44_100) * MAX_RECORD_SECONDS;
            self.bridge
                .drain_captured_frames(&mut self.rec_left, &mut self.rec_right, max_frames);
            rec.tick();
            self.dirty_waveform = true;
            changed = true;
        }
        changed
    }

    fn apply_adsr_drag(&mut self, nx: f32, ny: f32) {
        let Some(handle) = self.active_adsr_handle else {
            return;
        };
        let px = 0.04;
        let py = 0.14;
        let iw = 1.0 - 2.0 * px;
        let ih = 1.0 - 2.0 * py;
        let base_y = 1.0 - py;

        let cfg = self.pads[self.selected_pad].config;
        match handle {
            AdsrHandle::Attack => {
                let a_norm = ((nx - px) / (iw * 0.28)).clamp(0.0, 1.0);
                let ms = ms_from_norm(a_norm, 2000.0);
                self.update_selected_config(|c| c.attack_ms = ms);
            }
            AdsrHandle::DecaySustain => {
                let ax = px + norm_from_ms(cfg.attack_ms, 2000.0) * iw * 0.28;
                let d_norm = ((nx - ax) / (iw * 0.28)).clamp(0.0, 1.0);
                let d_ms = ms_from_norm(d_norm, 3000.0);
                let sustain = ((base_y - ny) / ih).clamp(0.0, 1.0);
                self.update_selected_config(|c| {
                    c.decay_ms = d_ms;
                    c.sustain = sustain;
                });
            }
            AdsrHandle::Release => {
                let ax = px + norm_from_ms(cfg.attack_ms, 2000.0) * iw * 0.28;
                let dx = ax + norm_from_ms(cfg.decay_ms, 3000.0) * iw * 0.28;
                let sx = dx + iw * 0.18;
                let r_norm = ((nx - sx) / (iw * 0.26)).clamp(0.0, 1.0);
                let r_ms = ms_from_norm(r_norm, 4000.0);
                self.update_selected_config(|c| c.release_ms = r_ms);
            }
        }
        self.dirty_adsr = true;
    }

    fn hit_test_piano_norm(&self, nx: f32, ny: f32) -> Option<i16> {
        let base = self.view_base_note;
        // Black keys sit on top in the upper 60% of the keybed.
        if ny <= 0.62 {
            for offset in 0..PIANO_NOTE_COUNT {
                let midi = base + offset;
                if is_black_key(midi) {
                    let (kx, kw) = key_norm_bounds(base, midi);
                    if nx >= kx && nx <= kx + kw {
                        return Some(midi);
                    }
                }
            }
        }
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = base + offset;
            if !is_black_key(midi) {
                let (kx, kw) = key_norm_bounds(base, midi);
                if nx >= kx && nx <= kx + kw {
                    return Some(midi);
                }
            }
        }
        None
    }

    fn norm_x_to_midi(&self, nx: f32) -> i16 {
        let base = self.view_base_note;
        let mut best_note = base;
        let mut best_dist = f32::MAX;
        for offset in 0..PIANO_NOTE_COUNT {
            let midi = base + offset;
            let (kx, kw) = key_norm_bounds(base, midi);
            let dist = (nx - (kx + kw * 0.5)).abs();
            if dist < best_dist {
                best_dist = dist;
                best_note = midi;
            }
        }
        best_note
    }
}

/// Wires all Slint UI callbacks and models onto a `SamplerWindow`.
pub(super) fn bind_window(
    window: &SamplerWindow,
    bridge: Arc<SharedAudioBridge>,
    url_open_mode: UrlOpenMode,
) -> Rc<RefCell<UiState>> {
    let state = Rc::new(RefCell::new(UiState::new(bridge, url_open_mode)));

    {
        let mut st = state.borrow_mut();
        window.set_pads(ModelRc::from(Rc::clone(&st.pad_model)));
        window.set_zone_bars(ModelRc::from(Rc::clone(&st.zone_model)));
        window.set_piano_keys(ModelRc::from(Rc::clone(&st.piano_model)));
        window.set_presets(ModelRc::from(Rc::clone(&st.preset_model)));
        st.sync_window(window);
    }

    // Preset bar & dropdown callbacks backed by SharedAudioBridge PresetLibrary
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_prev(move || {
            let mut s = st.borrow_mut();
            if s.bridge.step_preset(-1).is_ok() {
                s.reload_pads_from_bridge();
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_next(move || {
            let mut s = st.borrow_mut();
            if s.bridge.step_preset(1).is_ok() {
                s.reload_pads_from_bridge();
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_select(move |idx| {
            let mut s = st.borrow_mut();
            if let Ok(i) = usize::try_from(idx)
                && s.bridge.select_preset(i).is_ok()
            {
                s.reload_pads_from_bridge();
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_save(move || {
            let mut s = st.borrow_mut();
            // Factory presets are read-only; failure is silent (Save button is disabled).
            let _ = s.bridge.save_preset();
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_save_as_requested(move || {
            let suggested = {
                let mut s = st.borrow_mut();
                s.preset_edit_mode = Some(PresetEditMode::SaveAs);
                s.bridge.default_preset_copy_name()
            };
            if let Some(w) = weak.upgrade() {
                w.invoke_begin_preset_edit(
                    SharedString::from("SAVE AS"),
                    SharedString::from(suggested),
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_rename_requested(move |idx| {
            let maybe_name = {
                let mut s = st.borrow_mut();
                let Ok(i) = usize::try_from(idx) else {
                    return;
                };
                let snap = s.bridge.preset_snapshot();
                let Some(entry) = snap.summaries.get(i) else {
                    return;
                };
                if entry.is_factory() {
                    None
                } else {
                    let current = entry.name.clone();
                    s.preset_edit_mode = Some(PresetEditMode::Rename(i));
                    Some(current)
                }
            };
            if let Some(current_name) = maybe_name
                && let Some(w) = weak.upgrade()
            {
                w.invoke_begin_preset_edit(
                    SharedString::from("RENAME"),
                    SharedString::from(current_name),
                );
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_name_committed(move |raw_name| {
            let mut s = st.borrow_mut();
            match s.preset_edit_mode.take() {
                Some(PresetEditMode::SaveAs) => {
                    // Invalid or duplicate names fail silently (no status pill).
                    let _ = s.bridge.save_preset_as(raw_name.as_str());
                }
                Some(PresetEditMode::Rename(idx)) => {
                    // Invalid or duplicate names fail silently (no status pill).
                    let _ = s.bridge.rename_preset(idx, raw_name.as_str());
                }
                None => {}
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        window.on_preset_name_cancelled(move || {
            st.borrow_mut().preset_edit_mode = None;
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_delete(move |idx| {
            let mut s = st.borrow_mut();
            if let Ok(i) = usize::try_from(idx)
                && s.bridge.delete_preset(i).is_ok()
            {
                s.reload_pads_from_bridge();
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_preset_revert(move || {
            let mut s = st.borrow_mut();
            // Reverted preset name is unused without a status pill; `sync_window` refreshes UI.
            let _ = s.bridge.revert_preset();
            s.reload_pads_from_bridge();
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Sidechain LED help link
    {
        let st = Rc::clone(&state);
        window.on_sidechain_help_clicked(move || {
            let direct_opener: Option<UrlOpener> = {
                let mut s = st.borrow_mut();
                match &mut s.url_open_mode {
                    UrlOpenMode::Deferred { pending } => {
                        *pending = Some(SIDECHAIN_HELP_URL);
                        None
                    }
                    #[cfg(any(feature = "preview", test))]
                    UrlOpenMode::Immediate(opener) => Some(Rc::clone(opener)),
                }
            };
            // Invoke outside any `RefCell<UiState>` borrow so re-entrant UI callbacks cannot panic.
            if let Some(opener) = direct_opener {
                opener(SIDECHAIN_HELP_URL);
            }
        });
    }

    // Stop all
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_stop_all(move || {
            let mut s = st.borrow_mut();
            s.bridge.push_all_notes_off();
            s.pressed_note = None;
            s.playing_pad = None;
            s.auditioning = false;
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Clear all pads
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_clear_all(move || {
            let mut s = st.borrow_mut();
            s.bridge.clear_all_pads();
            s.pads = s.bridge.snapshot_pads();
            s.dirty_waveform = true;
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Modifier hotkey tracking (for standalone preview + FocusScope key events)
    {
        let st = Rc::clone(&state);
        window.on_ctrl_modifier_changed(move |held| {
            st.borrow_mut().ctrl_held = held;
        });
    }

    // Pad press / release
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_pad_pressed(move |idx, rec_mod| {
            let pad_idx = usize::try_from(idx).unwrap_or(0).min(NUM_PADS - 1);
            let mut s = st.borrow_mut();
            s.selected_pad = pad_idx;
            s.dirty_waveform = true;
            s.dirty_adsr = true;
            if rec_mod || s.ctrl_held {
                s.begin_recording(pad_idx);
            } else {
                s.playing_pad = Some(pad_idx);
                s.bridge.push_pad_on(pad_idx, 0.9);
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_pad_released(move |idx| {
            let pad_idx = usize::try_from(idx).unwrap_or(0).min(NUM_PADS - 1);
            let mut s = st.borrow_mut();
            if s.recording.is_some_and(|rec| rec.pad_idx == pad_idx) {
                s.finish_recording();
            } else {
                s.playing_pad = None;
                s.bridge.push_pad_off(pad_idx);
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Inspector header actions: Rec (hold), Load, Play (hold), Clear, Rename
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_pad_renamed(move |new_name| {
            let mut s = st.borrow_mut();
            let idx = s.selected_pad;
            if let Some(cleaned) = s.bridge.rename_pad(idx, new_name.as_str())
                && s.pads[idx].name != cleaned
            {
                s.pads[idx].name.clone_from(&cleaned);
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_rec_down(move || {
            let mut s = st.borrow_mut();
            let idx = s.selected_pad;
            s.begin_recording(idx);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_rec_up(move || {
            let mut s = st.borrow_mut();
            s.finish_recording();
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_load_clicked(move || {
            let mut s = st.borrow_mut();
            s.open_file_dialog_requested = true;
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_play_down(move || {
            let mut s = st.borrow_mut();
            let idx = s.selected_pad;
            s.auditioning = true;
            s.bridge.push_pad_on(idx, 0.9);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_play_up(move || {
            let mut s = st.borrow_mut();
            let idx = s.selected_pad;
            s.auditioning = false;
            s.bridge.push_pad_off(idx);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_clear_pad(move || {
            let mut s = st.borrow_mut();
            let idx = s.selected_pad;
            s.bridge.clear_pad(idx);
            s.pads = s.bridge.snapshot_pads();
            s.dirty_waveform = true;
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Waveform trim handles (surgical update: Slint already updated trim-start/trim-end)
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_trim_changed(move |is_end, norm| {
            let mut s = st.borrow_mut();
            s.update_selected_config(|c| {
                if is_end {
                    c.trim_end = norm.clamp(c.trim_start + 0.01, 1.0);
                } else {
                    c.trim_start = norm.clamp(0.0, c.trim_end - 0.01);
                }
            });
            if let Some(w) = weak.upgrade() {
                w.set_preset_modified(s.bridge.is_preset_modified());
            }
        });
    }

    // Direct ADSR OLED screen dragging (surgical update: ADSR properties + curve only)
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_adsr_screen_down(move |nx, ny| {
            let mut s = st.borrow_mut();
            let pts = plots::adsr_points_norm(s.pads[s.selected_pad].config);
            let d_a = (nx - pts[1].0).hypot(ny - pts[1].1);
            let d_ds = (nx - pts[2].0).hypot(ny - pts[2].1);
            let d_r = (nx - pts[4].0).hypot(ny - pts[4].1);
            s.active_adsr_handle = Some(if d_a <= d_ds && d_a <= d_r {
                AdsrHandle::Attack
            } else if d_ds <= d_r {
                AdsrHandle::DecaySustain
            } else {
                AdsrHandle::Release
            });
            s.apply_adsr_drag(nx, ny);
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_adsr_screen_move(move |nx, ny| {
            let mut s = st.borrow_mut();
            s.apply_adsr_drag(nx, ny);
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }

    // Knobs and Level fader (surgical updates: avoid rebuilding pad/zone/piano models on drag)
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_attack_changed(move |v| {
            let mut s = st.borrow_mut();
            let ms = ms_from_norm(v, 2000.0);
            s.update_selected_config(|c| c.attack_ms = ms);
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_decay_changed(move |v| {
            let mut s = st.borrow_mut();
            let ms = ms_from_norm(v, 3000.0);
            s.update_selected_config(|c| c.decay_ms = ms);
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_sustain_changed(move |v| {
            let mut s = st.borrow_mut();
            let sustain = v.clamp(0.0, 1.0);
            s.update_selected_config(|c| c.sustain = sustain);
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_release_changed(move |v| {
            let mut s = st.borrow_mut();
            let ms = ms_from_norm(v, 4000.0);
            s.update_selected_config(|c| c.release_ms = ms);
            s.dirty_adsr = true;
            if let Some(w) = weak.upgrade() {
                s.sync_adsr_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_level_changed(move |v| {
            let mut s = st.borrow_mut();
            let gain = v.clamp(0.0, 1.0);
            s.update_selected_config(|c| c.gain = gain);
            if let Some(w) = weak.upgrade() {
                w.set_preset_modified(s.bridge.is_preset_modified());
                w.set_level_text(SharedString::from(format!(
                    "{}%",
                    (gain * 100.0).round() as i32
                )));
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_pan_changed(move |v| {
            let mut s = st.borrow_mut();
            let pan = (v.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
            s.update_selected_config(|c| c.pan = pan);
            if let Some(w) = weak.upgrade() {
                w.set_preset_modified(s.bridge.is_preset_modified());
                w.set_pan_text(SharedString::from(format_pan(pan)));
            }
        });
    }

    // Note steppers
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_step_low(move |delta| {
            let mut s = st.borrow_mut();
            let d = i16::try_from(delta.clamp(-127, 127)).unwrap_or(0);
            s.update_selected_config(|c| {
                c.low_note = (c.low_note + d).clamp(0, c.high_note);
            });
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_step_root(move |delta| {
            let mut s = st.borrow_mut();
            let d = i16::try_from(delta.clamp(-127, 127)).unwrap_or(0);
            s.update_selected_config(|c| {
                c.root_note = (c.root_note + d).clamp(0, 127);
            });
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_step_high(move |delta| {
            let mut s = st.borrow_mut();
            let d = i16::try_from(delta.clamp(-127, 127)).unwrap_or(0);
            s.update_selected_config(|c| {
                c.high_note = (c.high_note + d).clamp(c.low_note, 127);
            });
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Toggles
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_pitch_toggled(move |on| {
            let mut s = st.borrow_mut();
            s.update_selected_config(|c| c.pitch_track = on);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_oneshot_toggled(move |on| {
            let mut s = st.borrow_mut();
            s.update_selected_config(|c| c.one_shot = on);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_mute_toggled(move |on| {
            let mut s = st.borrow_mut();
            s.update_selected_config(|c| c.muted = on);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Octave buttons
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_octave_down(move || {
            let mut s = st.borrow_mut();
            let max_base = 127 - PIANO_NOTE_COUNT + 1;
            s.view_base_note = (s.view_base_note - 12).clamp(0, max_base);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_octave_up(move || {
            let mut s = st.borrow_mut();
            let max_base = 127 - PIANO_NOTE_COUNT + 1;
            s.view_base_note = (s.view_base_note + 12).clamp(0, max_base);
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }

    // Key-zone bar hover cursor and dragging
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_zone_pointer_hover(move |nx, y_px, rail_w, rail_h| {
            let mut s = st.borrow_mut();
            s.zone_rail_hovered = true;
            let mode = ZoneCursorMode::from_hover(s.hit_test_zone_bar(nx, y_px, rail_w, rail_h));
            if let Some(w) = weak.upgrade() {
                s.set_zone_cursor_mode(&w, mode);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_zone_pointer_leave(move || {
            let mut s = st.borrow_mut();
            s.zone_rail_hovered = false;
            if let Some(w) = weak.upgrade() {
                s.set_zone_cursor_mode(&w, ZoneCursorMode::Default);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_zone_pointer_down(move |nx, y_px, rail_w, rail_h| {
            let mut s = st.borrow_mut();
            s.zone_rail_hovered = true;
            let Some((idx, mode)) = s.hit_test_zone_bar(nx, y_px, rail_w, rail_h) else {
                s.zone_drag = None;
                if let Some(w) = weak.upgrade() {
                    s.set_zone_cursor_mode(&w, ZoneCursorMode::Default);
                }
                return;
            };
            let switched = s.selected_pad != idx;
            s.selected_pad = idx;
            if switched {
                s.dirty_waveform = true;
                s.dirty_adsr = true;
            }
            let cfg = s.pads[idx].config;
            let start_note = s.norm_x_to_midi(nx);
            s.zone_drag = Some(ZoneDragOrigin {
                pad_idx: idx,
                mode,
                start_note,
                orig_low: cfg.low_note,
                orig_high: cfg.high_note,
                orig_root: cfg.root_note,
            });
            let cursor_mode = match mode {
                ZoneDragMode::Left | ZoneDragMode::Right => ZoneCursorMode::Resize,
                ZoneDragMode::Move => ZoneCursorMode::Grabbing,
            };
            if let Some(w) = weak.upgrade() {
                s.set_zone_cursor_mode(&w, cursor_mode);
                if switched {
                    s.sync_window(&w);
                } else {
                    s.sync_zone_and_piano_only(&w);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_zone_pointer_move(move |nx| {
            let mut s = st.borrow_mut();
            let Some(orig) = s.zone_drag else {
                return;
            };
            let idx = orig.pad_idx;
            let note = s.norm_x_to_midi(nx);
            match orig.mode {
                ZoneDragMode::Left => {
                    let low = note.clamp(0, s.pads[idx].config.high_note);
                    if low == s.pads[idx].config.low_note {
                        return;
                    }
                    s.pads[idx].config.low_note = low;
                    s.bridge.update_pad_config(idx, |c| c.low_note = low);
                }
                ZoneDragMode::Right => {
                    let high = note.clamp(s.pads[idx].config.low_note, 127);
                    if high == s.pads[idx].config.high_note {
                        return;
                    }
                    s.pads[idx].config.high_note = high;
                    s.bridge.update_pad_config(idx, |c| c.high_note = high);
                }
                ZoneDragMode::Move => {
                    let raw_delta = note - orig.start_note;
                    let min_delta = -orig.orig_low;
                    let max_delta = 127 - orig.orig_high;
                    let delta = raw_delta.clamp(min_delta, max_delta);
                    let low = orig.orig_low + delta;
                    let high = orig.orig_high + delta;
                    let root = (orig.orig_root + delta).clamp(0, 127);
                    if low == s.pads[idx].config.low_note
                        && high == s.pads[idx].config.high_note
                        && root == s.pads[idx].config.root_note
                    {
                        return;
                    }
                    s.pads[idx].config.low_note = low;
                    s.pads[idx].config.high_note = high;
                    s.pads[idx].config.root_note = root;
                    s.bridge.update_pad_config(idx, |c| {
                        c.low_note = low;
                        c.high_note = high;
                        c.root_note = root;
                    });
                }
            }
            if let Some(w) = weak.upgrade() {
                s.sync_zone_and_piano_only(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_zone_pointer_up(move |nx, y_px, rail_w, rail_h| {
            let mut s = st.borrow_mut();
            let was_dragging = s.zone_drag.take().is_some();
            let rest_cursor =
                ZoneCursorMode::from_hover(s.hit_test_zone_bar(nx, y_px, rail_w, rail_h));
            if let Some(w) = weak.upgrade() {
                s.set_zone_cursor_mode(&w, rest_cursor);
                if was_dragging {
                    // Update pad card low/high range badge on release.
                    s.sync_window(&w);
                }
            }
        });
    }

    // Piano interaction (click, Shift+click root note, glissando drag)
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_piano_pointer_down(move |nx, ny, shift_mod| {
            let mut s = st.borrow_mut();
            let Some(note) = s.hit_test_piano_norm(nx, ny) else {
                return;
            };
            if shift_mod || s.shift_held {
                s.update_selected_config(|c| {
                    c.root_note = note;
                    if note < c.low_note {
                        c.low_note = note;
                    }
                    if note > c.high_note {
                        c.high_note = note;
                    }
                });
            } else {
                if let Some(prev) = s.pressed_note.replace(note) {
                    s.bridge.push_note_off(prev);
                }
                s.bridge.push_note_on(note, 0.85);
            }
            if let Some(w) = weak.upgrade() {
                s.sync_window(&w);
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_piano_pointer_move(move |nx, ny| {
            let mut s = st.borrow_mut();
            let Some(prev) = s.pressed_note else {
                return;
            };
            if let Some(note) = s.hit_test_piano_norm(nx, ny)
                && note != prev
            {
                s.bridge.push_note_off(prev);
                s.bridge.push_note_on(note, 0.85);
                s.pressed_note = Some(note);
                if let Some(w) = weak.upgrade() {
                    s.sync_window(&w);
                }
            }
        });
    }
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        window.on_piano_pointer_up(move || {
            let mut s = st.borrow_mut();
            if let Some(note) = s.pressed_note.take() {
                s.bridge.push_note_off(note);
                if let Some(w) = weak.upgrade() {
                    s.sync_window(&w);
                }
            }
        });
    }

    state
}

#[inline]
fn is_sidechain_active(bridge: &SharedAudioBridge) -> bool {
    let (_, _, act_mask, _) = bridge.input_diag();
    (act_mask & (1 << 1)) != 0
}

#[inline]
fn color_from_rgb(rgb: u32) -> Color {
    Color::from_rgb_u8(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
    )
}

#[inline]
fn ms_from_norm(norm: f32, max_ms: f32) -> f32 {
    let t = norm.clamp(0.0, 1.0);
    1.0 + t * t * (max_ms - 1.0)
}

#[inline]
fn norm_from_ms(ms: f32, max_ms: f32) -> f32 {
    ((ms - 1.0) / (max_ms - 1.0)).clamp(0.0, 1.0).sqrt()
}

fn format_ms(ms: f32) -> String {
    if ms >= 1000.0 {
        format!("{:.2} s", ms / 1000.0)
    } else {
        format!("{} ms", ms.round() as i32)
    }
}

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

fn note_name(midi: i16) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let idx = usize::try_from(midi.rem_euclid(12)).unwrap_or(0);
    let oct = midi.div_euclid(12) - 1;
    format!("{}{}", NAMES[idx], oct)
}

const fn is_black_key(midi: i16) -> bool {
    matches!(midi.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

const fn white_key_index_from_base(base: i16, midi: i16) -> i32 {
    let mut count = 0;
    let mut n = base;
    while n < midi {
        if !is_black_key(n) {
            count += 1;
        }
        n += 1;
    }
    count
}

fn key_norm_bounds(base: i16, midi: i16) -> (f32, f32) {
    let white_idx = white_key_index_from_base(base, midi) as f32;
    let white_w = 1.0 / TOTAL_WHITE_KEYS;
    if !is_black_key(midi) {
        (white_idx * white_w, white_w)
    } else {
        let black_w = white_w * 0.62;
        (white_idx * white_w - black_w * 0.5, black_w)
    }
}

/// Synchronizes standalone preview Audio I/O lists and status indicators onto `SamplerWindow`.
#[cfg(any(feature = "preview", test))]
fn sync_audio_models<B: crate::preview_audio::AudioBackend>(
    win: &SamplerWindow,
    host: &crate::preview_audio::PreviewAudioHost<B>,
    out_model: &Rc<VecModel<AudioDeviceData>>,
    in_model: &Rc<VecModel<AudioDeviceData>>,
) {
    let map_options = |opts: Vec<crate::preview_audio::AudioMenuOption>| -> Vec<AudioDeviceData> {
        opts.into_iter()
            .enumerate()
            .map(|(i, opt)| AudioDeviceData {
                index: i32::try_from(i).unwrap_or(0),
                name: SharedString::from(opt.name),
                detail: SharedString::from(opt.detail),
                active: opt.active,
            })
            .collect()
    };

    out_model.set_vec(map_options(host.output_options()));
    in_model.set_vec(map_options(host.input_options()));
    win.set_audio_output_active(host.is_output_active());
    win.set_sidechain_active(host.is_sidechain_active());
    win.set_audio_rate_text(SharedString::from(host.sample_rate_label()));
    win.set_audio_status_text(SharedString::from(host.status_text()));
}

/// Binds standalone preview Audio I/O popover models and callbacks onto a `SamplerWindow`.
#[cfg(any(feature = "preview", test))]
pub(super) fn bind_standalone_audio<B: crate::preview_audio::AudioBackend + 'static>(
    window: &SamplerWindow,
    host: Rc<RefCell<crate::preview_audio::PreviewAudioHost<B>>>,
) {
    let out_model = Rc::new(VecModel::default());
    let in_model = Rc::new(VecModel::default());

    window.set_standalone_mode(true);
    window.set_audio_outputs(ModelRc::from(Rc::clone(&out_model)));
    window.set_audio_inputs(ModelRc::from(Rc::clone(&in_model)));
    sync_audio_models(window, &host.borrow(), &out_model, &in_model);

    {
        let h = Rc::clone(&host);
        let weak = window.as_weak();
        let out_m = Rc::clone(&out_model);
        let in_m = Rc::clone(&in_model);
        window.on_audio_output_select(move |idx| {
            let Ok(i) = usize::try_from(idx) else {
                return;
            };
            let mut audio = h.borrow_mut();
            audio.select_output_index(i);
            if let Some(w) = weak.upgrade() {
                sync_audio_models(&w, &audio, &out_m, &in_m);
            }
        });
    }
    {
        let h = Rc::clone(&host);
        let weak = window.as_weak();
        let out_m = Rc::clone(&out_model);
        let in_m = Rc::clone(&in_model);
        window.on_audio_input_select(move |idx| {
            let Ok(i) = usize::try_from(idx) else {
                return;
            };
            let mut audio = h.borrow_mut();
            audio.select_input_index(i);
            if let Some(w) = weak.upgrade() {
                sync_audio_models(&w, &audio, &out_m, &in_m);
            }
        });
    }
    {
        let h = Rc::clone(&host);
        let weak = window.as_weak();
        let out_m = Rc::clone(&out_model);
        let in_m = Rc::clone(&in_model);
        window.on_audio_refresh_devices(move || {
            let mut audio = h.borrow_mut();
            audio.refresh_devices();
            if let Some(w) = weak.upgrade() {
                sync_audio_models(&w, &audio, &out_m, &in_m);
            }
        });
    }
}

/// Interactive desktop preview using Slint's winit + software backend.
#[cfg(feature = "preview")]
pub(crate) fn run_preview() -> Result<(), slint::PlatformError> {
    use std::time::Duration;

    use crate::preview_audio::{PreviewAudioHost, platform_backend};

    let bridge = Arc::new(SharedAudioBridge::new());
    let host = Rc::new(RefCell::new(PreviewAudioHost::new(
        Arc::clone(&bridge),
        platform_backend(),
    )));
    host.borrow_mut().start_default_output();

    let window = SamplerWindow::new()?;
    let state = bind_window(
        &window,
        bridge,
        UrlOpenMode::Immediate(Rc::new(crate::platform::open_url)),
    );
    bind_standalone_audio(&window, Rc::clone(&host));

    // Drive recording blink, live waveform drain, and sidechain LED polling at 25 Hz.
    let timer = slint::Timer::default();
    {
        let st = Rc::clone(&state);
        let weak = window.as_weak();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(40),
            move || {
                let mut s = st.borrow_mut();
                let ctrl = s.ctrl_held;
                if s.on_timer(ctrl)
                    && let Some(w) = weak.upgrade()
                {
                    s.sync_window(&w);
                }
            },
        );
    }

    let result = window.run();
    drop(timer);
    drop(host);
    result
}

/// Renders one headless software frame of the sampler UI into RGBA bytes for visual inspection.
#[cfg(feature = "preview")]
pub(crate) fn render_preview_rgba(
    width: i32,
    height: i32,
    ctrl_armed: bool,
) -> Option<(Vec<u8>, u32, u32)> {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface = ViewSurface::new(width, height, bridge)?;
    if ctrl_armed {
        let _ = surface.on_mouse_move(220, 125, true);
    }
    let (pixels, w, h) = surface.present_pixels();
    let uw = u32::try_from(w).ok()?;
    let uh = u32::try_from(h).ok()?;
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &p in pixels {
        rgba.push(((p >> 16) & 0xFF) as u8);
        rgba.push(((p >> 8) & 0xFF) as u8);
        rgba.push((p & 0xFF) as u8);
        rgba.push(255);
    }
    Some((rgba, uw, uh))
}
