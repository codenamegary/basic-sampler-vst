//! Pointer, drag, timer, recording, and file-drop input handlers for `SamplerUi`.

use super::layout::{adsr_curve_points, note_name};
use super::{
    AdsrHandle, DragTarget, MAX_RECORD_SECONDS, PIANO_NOTE_COUNT, SamplerUi, TrimHandle,
    UiMouseResult, ZoneDragMode,
};
use crate::draw::Rect;
use crate::sampler::PadConfig;

impl SamplerUi {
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
}
