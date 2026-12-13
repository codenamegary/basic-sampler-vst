//! UI layout geometry, hit-testing, coordinate conversion, and formatting helpers.

use super::{PIANO_NOTE_COUNT, SamplerUi, ZoneBarLayout};
use crate::draw::Rect;
use crate::sampler::PadConfig;

impl SamplerUi {
    pub(super) fn stop_all_btn_rect(&self) -> Rect {
        Rect::new(self.width - 92, 10, 72, 24)
    }

    pub(super) fn clear_all_btn_rect(&self) -> Rect {
        Rect::new(260, 52, 52, 20)
    }

    pub(super) fn rec_btn_rect(&self) -> Rect {
        Rect::new(self.width - 284, 51, 60, 22)
    }

    pub(super) fn load_btn_rect(&self) -> Rect {
        Rect::new(self.width - 216, 51, 60, 22)
    }

    pub(super) fn play_btn_rect(&self) -> Rect {
        Rect::new(self.width - 148, 51, 60, 22)
    }

    pub(super) fn clear_pad_btn_rect(&self) -> Rect {
        Rect::new(self.width - 80, 51, 60, 22)
    }

    pub(super) fn pad_rect(&self, idx: usize) -> Rect {
        let col = i32::try_from(idx % 2).unwrap_or(0);
        let row = i32::try_from(idx / 2).unwrap_or(0);
        let w = 140;
        let h = 66;
        let gap = 12;
        Rect::new(20 + col * (w + gap), 82 + row * (h + gap), w, h)
    }

    pub(super) fn waveform_rect(&self) -> Rect {
        Rect::new(352, 82, self.width - 372, 96)
    }

    pub(super) fn adsr_rect(&self) -> Rect {
        Rect::new(352, 192, 338, 62)
    }

    pub(super) fn fader_track_rect(&self, idx: usize) -> Rect {
        if idx < 4 {
            let i = i32::try_from(idx).unwrap_or(0);
            Rect::new(382 + i * 84, 276, 24, 88)
        } else {
            Rect::new(724, 212, 28, 152)
        }
    }

    pub(super) fn fader_hit_rect(&self, idx: usize) -> Rect {
        let t = self.fader_track_rect(idx);
        Rect::new(t.x - 10, t.y - 6, t.w + 20, t.h + 12)
    }

    pub(super) fn stepper_box_rect(&self, col: usize) -> Rect {
        let i = i32::try_from(col).unwrap_or(0);
        Rect::new(792 + i * 71, 210, 65, 24)
    }

    pub(super) fn stepper_button_rects(&self, col: usize) -> (Rect, Rect) {
        let b = self.stepper_box_rect(col);
        (
            Rect::new(b.x, b.y, 18, b.h),
            Rect::new(b.x + b.w - 18, b.y, 18, b.h),
        )
    }

    pub(super) fn pitch_toggle_rect(&self) -> Rect {
        Rect::new(792, 254, 100, 26)
    }

    pub(super) fn oneshot_toggle_rect(&self) -> Rect {
        Rect::new(900, 254, 100, 26)
    }

    pub(super) fn mute_toggle_rect(&self) -> Rect {
        Rect::new(792, 288, 100, 26)
    }

    pub(super) fn pan_track_rect(&self) -> Rect {
        Rect::new(824, 344, 134, 16)
    }

    pub(super) fn pan_hit_rect(&self) -> Rect {
        let r = self.pan_track_rect();
        Rect::new(r.x - 4, r.y - 6, r.w + 8, r.h + 12)
    }

    pub(super) fn oct_down_rect(&self) -> Rect {
        Rect::new(self.width - 132, 403, 52, 21)
    }

    pub(super) fn oct_up_rect(&self) -> Rect {
        Rect::new(self.width - 72, 403, 52, 21)
    }

    pub(super) fn lanes_rect(&self) -> Rect {
        Rect::new(20, 430, self.width - 40, 84)
    }

    pub(super) fn piano_rect(&self) -> Rect {
        Rect::new(20, 514, self.width - 40, self.height - 530)
    }

    pub(super) fn compute_zone_bars(&self) -> Vec<ZoneBarLayout> {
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

    pub(super) fn fader_norm(&self, idx: usize) -> f32 {
        let c = self.pads[self.selected_pad].config;
        match idx {
            0 => (c.attack_ms / 2000.0).clamp(0.0, 1.0),
            1 => ((c.decay_ms - 5.0) / 2995.0).clamp(0.0, 1.0),
            2 => c.sustain.clamp(0.0, 1.0),
            3 => ((c.release_ms - 5.0) / 3995.0).clamp(0.0, 1.0),
            _ => (c.gain / 1.5).clamp(0.0, 1.0),
        }
    }

    pub(super) fn fader_text(&self, idx: usize) -> String {
        let c = self.pads[self.selected_pad].config;
        match idx {
            0 => format_ms(c.attack_ms),
            1 => format_ms(c.decay_ms),
            2 => format!("{}%", (c.sustain * 100.0).round() as i32),
            3 => format_ms(c.release_ms),
            _ => format!("{}%", (c.gain * 100.0).round() as i32),
        }
    }

    pub(super) fn piano_key_rect(&self, midi: i16) -> Rect {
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

    pub(super) fn x_to_midi_note(&self, x: i32) -> i16 {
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

    pub(super) fn hit_test_pad(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.pads.len()).find(|&idx| self.pad_rect(idx).contains(x, y))
    }

    pub(super) fn hit_test_piano(&self, x: i32, y: i32) -> Option<i16> {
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

pub(super) fn adsr_curve_points(
    rect: Rect,
    cfg: PadConfig,
) -> (i32, i32, i32, i32, i32, i32, i32, i32) {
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

pub(super) fn format_ms(ms: f32) -> String {
    if ms >= 1000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!("{}ms", ms.round() as i32)
    }
}

pub(super) fn format_pan(pan: f32) -> String {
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

pub(super) fn note_name(midi: i16) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let idx = usize::try_from(midi.rem_euclid(12)).unwrap_or(0);
    let oct = midi.div_euclid(12) - 1;
    format!("{}{}", NAMES[idx], oct)
}

pub(super) const fn is_black_key(midi: i16) -> bool {
    matches!(midi.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

fn white_key_index_from_base(base: i16, midi: i16) -> i32 {
    let mut count = 0;
    for n in base..midi {
        if !is_black_key(n) {
            count += 1;
        }
    }
    count
}
