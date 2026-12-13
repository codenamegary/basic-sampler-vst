//! Software framebuffer rendering for pads, inspector, waveform, ADSR, zones, and piano.

use super::layout::{adsr_curve_points, format_pan, is_black_key, note_name};
use super::{
    COLOR_BLACK_KEY, COLOR_CHASSIS, COLOR_PANEL, COLOR_RAISED, COLOR_REC_BRIGHT, COLOR_REC_SOFT,
    COLOR_RECESS, COLOR_SEAM, COLOR_TEXT, COLOR_TEXT_DARK, COLOR_TEXT_MUTED, COLOR_WHITE_KEY,
    COLOR_WHITE_KEY_BORDER, DragTarget, PAD_COLORS, PIANO_NOTE_COUNT, SamplerUi,
};
use crate::draw::{Framebuffer, Rect, blend_rgb, measure_text_width};
use crate::sampler::{NUM_PADS, PadConfig};
use crate::wav::SampleBuffer;

impl SamplerUi {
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
}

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
