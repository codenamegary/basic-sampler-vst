//! Platform-independent sampler UI state, hit testing, software rendering, and view surface.

#![cfg_attr(
    not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
    expect(
        dead_code,
        reason = "only instantiated by native window backends (win32/x11/macos)"
    )
)]

mod input;
mod layout;
mod render;
mod surface;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use crate::bridge::SharedAudioBridge;
use crate::draw::Rect;
use crate::sampler::{NUM_PADS, PadConfig, PadState};

#[cfg_attr(
    not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
    expect(
        unused_imports,
        reason = "re-exported for native window backends (win32/x11/macos)"
    )
)]
pub(crate) use surface::ViewSurface;

pub(crate) const VIEW_WIDTH: i32 = 1020;
pub(crate) const VIEW_HEIGHT: i32 = 640;

pub(super) const COLOR_CHASSIS: u32 = 0x0021_2328;
pub(super) const COLOR_PANEL: u32 = 0x0027_2A30;
pub(super) const COLOR_RECESS: u32 = 0x0018_1A1E;
pub(super) const COLOR_RAISED: u32 = 0x002F_333B;
pub(super) const COLOR_SEAM: u32 = 0x0033_3740;
pub(super) const COLOR_TEXT: u32 = 0x00EE_F0F4;
pub(super) const COLOR_TEXT_MUTED: u32 = 0x0098_9FA9;
pub(super) const COLOR_TEXT_DARK: u32 = 0x0014_161A;
pub(super) const COLOR_WHITE_KEY: u32 = 0x00EC_EEF1;
pub(super) const COLOR_WHITE_KEY_BORDER: u32 = 0x00C5_CBD4;
pub(super) const COLOR_BLACK_KEY: u32 = 0x001C_1E23;
pub(super) const COLOR_REC_SOFT: u32 = 0x00B8_4640;
pub(super) const COLOR_REC_BRIGHT: u32 = 0x00FF_5B4F;

pub(super) const PAD_COLORS: [u32; NUM_PADS] = [
    0x00E5_9A3C,
    0x004C_9BE8,
    0x005A_B57B,
    0x00DF_6458,
    0x00D8_BF4C,
    0x009A_7BE0,
    0x0047_B3B0,
    0x00D6_6FA0,
];

pub(super) const PIANO_NOTE_COUNT: i16 = 49; // 4 full octaves inclusive
pub(super) const MAX_RECORD_SECONDS: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiMouseResult {
    pub(crate) dirty: bool,
    pub(crate) open_file_dialog: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TrimHandle {
    Start,
    End,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdsrHandle {
    Attack,
    DecaySustain,
    Release,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ZoneDragMode {
    Left,
    Right,
    Move {
        start_note: i16,
        orig_low: i16,
        orig_high: i16,
        orig_root: i16,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DragTarget {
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

pub(super) struct ZoneBarLayout {
    pub(super) pad_idx: usize,
    pub(super) bar_rect: Rect,
}

pub(crate) struct SamplerUi {
    pub(super) bridge: Arc<SharedAudioBridge>,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) pads: [PadState; NUM_PADS],
    pub(super) selected_pad: usize,
    pub(super) hovered_pad: Option<usize>,
    pub(super) ctrl_held: bool,
    pub(super) view_base_note: i16,
    pub(super) active_drag: Option<DragTarget>,
    pub(super) pressed_note: Option<i16>,
    pub(super) rec_left: Vec<f32>,
    pub(super) rec_right: Vec<f32>,
    pub(super) status_text: String,
}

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

    pub(super) fn recording_pad(&self) -> Option<usize> {
        match self.active_drag {
            Some(DragTarget::PadRecord(idx) | DragTarget::RecBtn(idx)) => Some(idx),
            _ => None,
        }
    }

    pub(super) fn update_selected_config(&mut self, f: impl Fn(&mut PadConfig)) {
        let idx = self.selected_pad;
        f(&mut self.pads[idx].config);
        self.bridge.update_pad_config(idx, f);
    }
}
