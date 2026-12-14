//! Procedural OLED waveform and ADSR curve renderers outputting Slint `Image` buffers.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::sampler::PadConfig;
use crate::wav::SampleBuffer;

pub(super) const WAVEFORM_IMG_W: u32 = 640;
pub(super) const WAVEFORM_IMG_H: u32 = 94;
pub(super) const ADSR_IMG_W: u32 = 316;
pub(super) const ADSR_IMG_H: u32 = 66;

const WAVEFORM_COLS: usize = WAVEFORM_IMG_W as usize;
const BG_R: f32 = 26.0;
const BG_G: f32 = 29.0;
const BG_B: f32 = 34.0;

#[inline]
fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

#[inline]
const fn rgb_parts(rgb: u32) -> (f32, f32, f32) {
    (
        ((rgb >> 16) & 0xFF) as f32,
        ((rgb >> 8) & 0xFF) as f32,
        (rgb & 0xFF) as f32,
    )
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Renders a pad's static sample waveform onto a matte charcoal OLED image.
#[must_use]
pub(super) fn render_waveform_image(sample: Option<&SampleBuffer>, accent_rgb: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(WAVEFORM_IMG_W, WAVEFORM_IMG_H);
    let pixels = buf.make_mut_slice();
    let w = WAVEFORM_COLS;
    let h = WAVEFORM_IMG_H as usize;
    let mid = h as f32 * 0.5;
    let (ar, ag, ab) = rgb_parts(accent_rgb);

    // Precompute max amplitude per column on the stack (no heap allocation).
    let mut col_amps = [0.0f32; WAVEFORM_COLS];
    if let Some(sb) = sample {
        let peaks = &sb.peaks;
        if let Some(&last_peak) = peaks.last() {
            for (x, amp) in col_amps.iter_mut().enumerate() {
                let idx = (x * peaks.len()) / w;
                let (min_v, max_v) = peaks.get(idx).copied().unwrap_or(last_peak);
                *amp = min_v.abs().max(max_v.abs()).clamp(0.0, 1.0);
            }
        }
    }

    for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
        let is_mid = y == h / 2;
        let is_dash = y % 4 < 2;
        let dy = (y as f32 - mid).abs();

        for (x, (px, &col_amp)) in row.iter_mut().zip(&col_amps).enumerate() {
            let mut r = BG_R;
            let mut g = BG_G;
            let mut b = BG_B;

            if is_mid {
                r = 44.0;
                g = 48.0;
                b = 56.0;
            } else if x % 80 == 0 && is_dash {
                r = 36.0;
                g = 40.0;
                b = 46.0;
            }

            let amp_px = col_amp * (mid - 7.0);
            if amp_px > 0.2 {
                let cov = 1.0 - smoothstep(amp_px - 0.8, amp_px + 0.8, dy);
                if cov > 0.001 {
                    let core = 1.0 - smoothstep(amp_px * 0.45, amp_px, dy);
                    let boost = 0.72 + 0.28 * core;
                    r = lerp(r, (ar * boost).min(255.0), cov);
                    g = lerp(g, (ag * boost).min(255.0), cov);
                    b = lerp(b, (ab * boost).min(255.0), cov);
                }
            }

            *px = Rgba8Pixel::new(r as u8, g as u8, b as u8, 255);
        }
    }

    Image::from_rgba8(buf)
}

/// Renders live sidechain recording samples onto the OLED screen in vermilion red.
#[must_use]
pub(super) fn render_recording_waveform_image(left: &[f32], right: &[f32]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(WAVEFORM_IMG_W, WAVEFORM_IMG_H);
    let pixels = buf.make_mut_slice();
    let w = WAVEFORM_COLS;
    let h = WAVEFORM_IMG_H as usize;
    let mid = h as f32 * 0.5;
    let n = left.len().min(right.len());

    let mut col_amps = [0.0f32; WAVEFORM_COLS];
    if n > 0 {
        for (x, amp) in col_amps.iter_mut().enumerate() {
            let start = (x * n) / w;
            let end = (((x + 1) * n) / w).max(start + 1).min(n);
            let peak = left[start..end]
                .iter()
                .zip(&right[start..end])
                .fold(0.0f32, |acc, (&l, &r)| acc.max(l.abs()).max(r.abs()));
            *amp = peak.clamp(0.0, 1.0);
        }
    }

    for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
        let is_mid = y == h / 2;
        let dy = (y as f32 - mid).abs();

        for (px, &col_amp) in row.iter_mut().zip(&col_amps) {
            let mut r = BG_R + 4.0;
            let mut g = BG_G;
            let mut b = BG_B;

            if is_mid {
                r = 66.0;
                g = 36.0;
                b = 38.0;
            }

            let amp_px = col_amp * (mid - 7.0);
            if amp_px > 0.2 {
                let cov = 1.0 - smoothstep(amp_px - 0.8, amp_px + 0.8, dy);
                if cov > 0.001 {
                    r = lerp(r, 255.0, cov);
                    g = lerp(g, 92.0, cov);
                    b = lerp(b, 78.0, cov);
                }
            }

            *px = Rgba8Pixel::new(r as u8, g as u8, b as u8, 255);
        }
    }

    Image::from_rgba8(buf)
}

/// Computes normalized ADSR curve points inside `[0..1] x [0..1]` using perceptual scaling.
#[must_use]
pub(super) fn adsr_points_norm(cfg: PadConfig) -> [(f32, f32); 5] {
    let px = 0.04;
    let py = 0.14;
    let iw = 1.0 - 2.0 * px;
    let ih = 1.0 - 2.0 * py;

    let a_n = ((cfg.attack_ms - 1.0) / 1999.0).clamp(0.0, 1.0).sqrt();
    let d_n = ((cfg.decay_ms - 1.0) / 2999.0).clamp(0.0, 1.0).sqrt();
    let r_n = ((cfg.release_ms - 1.0) / 3999.0).clamp(0.0, 1.0).sqrt();
    let s_n = cfg.sustain.clamp(0.0, 1.0);

    let x0 = px;
    let ax = x0 + a_n * iw * 0.28;
    let dx = ax + d_n * iw * 0.28;
    let sx = dx + iw * 0.18;
    let rx = sx + r_n * iw * 0.26;

    let base_y = 1.0 - py;
    let peak_y = py;
    let sy = base_y - s_n * ih;

    [(x0, base_y), (ax, peak_y), (dx, sy), (sx, sy), (rx, base_y)]
}

fn dist_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = (vx * vx + vy * vy).max(1e-6);
    let t = clamp01((wx * vx + wy * vy) / len2);
    (px - (ax + t * vx)).hypot(py - (ay + t * vy))
}

/// Renders an anti-aliased ADSR envelope curve with subtle fill and control nodes.
#[must_use]
pub(super) fn render_adsr_image(cfg: PadConfig, accent_rgb: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(ADSR_IMG_W, ADSR_IMG_H);
    let pixels = buf.make_mut_slice();
    let w = ADSR_IMG_W as usize;
    let h = ADSR_IMG_H as usize;
    let wf = w as f32;
    let hf = h as f32;
    let (ar, ag, ab) = rgb_parts(accent_rgb);

    let norm = adsr_points_norm(cfg);
    let pts: [(f32, f32); 5] = norm.map(|(x, y)| (x * wf, y * hf));
    let base_y = pts[0].1;
    let env_h = (base_y - pts[1].1).max(1.0);

    for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
        let fy = y as f32 + 0.5;
        let is_grid = y == h / 2 || y == h - 9;

        for (x, px) in row.iter_mut().enumerate() {
            let fx = x as f32 + 0.5;
            let mut r = BG_R;
            let mut g = BG_G;
            let mut b = BG_B;

            // Subtle horizontal reference grid
            if is_grid {
                r = 36.0;
                g = 40.0;
                b = 46.0;
            }

            // Translucent fill beneath curve
            if fx >= pts[0].0 && fx <= pts[4].0 {
                let mut curve_y = base_y;
                for seg in pts.windows(2) {
                    if fx >= seg[0].0 && fx <= seg[1].0 {
                        let span = (seg[1].0 - seg[0].0).max(1e-6);
                        let t = (fx - seg[0].0) / span;
                        curve_y = lerp(seg[0].1, seg[1].1, t);
                        break;
                    }
                }
                if fy >= curve_y && fy <= base_y {
                    let fade = 0.24 * (1.0 - ((fy - curve_y) / env_h) * 0.55);
                    r = lerp(r, ar, fade);
                    g = lerp(g, ag, fade);
                    b = lerp(b, ab, fade);
                }
            }

            // Anti-aliased envelope stroke
            let mut min_d = f32::MAX;
            for seg in pts.windows(2) {
                min_d = min_d.min(dist_segment(fx, fy, seg[0].0, seg[0].1, seg[1].0, seg[1].1));
            }
            let stroke = 1.0 - smoothstep(0.85, 1.85, min_d);
            if stroke > 0.001 {
                r = lerp(r, (ar + 16.0).min(255.0), stroke);
                g = lerp(g, (ag + 16.0).min(255.0), stroke);
                b = lerp(b, (ab + 16.0).min(255.0), stroke);
            }

            // Crisp circular control nodes at Attack peak, Decay knee, Release knee
            for &(nx, ny) in &pts[1..4] {
                let d = (fx - nx).hypot(fy - ny);
                let ring = 1.0 - smoothstep(3.2, 4.1, d);
                if ring > 0.001 {
                    r = lerp(r, BG_R, ring);
                    g = lerp(g, BG_G, ring);
                    b = lerp(b, BG_B, ring);
                }
                let dot = 1.0 - smoothstep(2.2, 3.1, d);
                if dot > 0.001 {
                    r = lerp(r, 246.0, dot);
                    g = lerp(g, 246.0, dot);
                    b = lerp(b, 242.0, dot);
                }
            }

            *px = Rgba8Pixel::new(r as u8, g as u8, b as u8, 255);
        }
    }

    Image::from_rgba8(buf)
}
