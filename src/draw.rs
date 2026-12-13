//! Zero-dependency 2D software pixel renderer and embedded 5x7 bitmap font.
//!
//! Pixels are stored as little-endian `0x00RRGGBB` (`[B, G, R, 0]` in memory),
//! matching a top-down 32-bit Windows `BI_RGB` DIB for direct `StretchDIBits` blits.

#![cfg_attr(
    not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
    expect(
        dead_code,
        reason = "only used by native window backends (win32/x11/macos)"
    )
)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Rect {
    #[must_use]
    pub(crate) const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    #[must_use]
    pub(crate) const fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub(crate) struct Framebuffer {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Framebuffer {
    #[must_use]
    pub(crate) fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width.saturating_mul(height)],
        }
    }

    pub(crate) fn resize(&mut self, width: usize, height: usize) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.pixels.resize(width.saturating_mul(height), 0);
    }

    #[must_use]
    pub(crate) fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub(crate) fn height(&self) -> usize {
        self.height
    }

    #[must_use]
    pub(crate) fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub(crate) fn clear(&mut self, color: u32) {
        self.pixels.fill(color);
    }

    #[inline]
    pub(crate) fn put_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x < 0 || y < 0 {
            return;
        }
        let (Ok(ux), Ok(uy)) = (usize::try_from(x), usize::try_from(y)) else {
            return;
        };
        if ux < self.width && uy < self.height {
            self.pixels[uy * self.width + ux] = color;
        }
    }

    pub(crate) fn fill_rect(&mut self, rect: Rect, color: u32) {
        if rect.w <= 0 || rect.h <= 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let max_x = i32::try_from(self.width).unwrap_or(i32::MAX);
        let max_y = i32::try_from(self.height).unwrap_or(i32::MAX);
        let x1 = (rect.x + rect.w).min(max_x);
        let y1 = (rect.y + rect.h).min(max_y);
        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let (Ok(ux0), Ok(ux1)) = (usize::try_from(x0), usize::try_from(x1)) else {
            return;
        };
        for y in y0..y1 {
            if let Ok(uy) = usize::try_from(y) {
                let row = uy * self.width;
                self.pixels[row + ux0..row + ux1].fill(color);
            }
        }
    }

    pub(crate) fn fill_rounded_rect(&mut self, rect: Rect, radius: i32, color: u32) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let r = radius.max(0).min(rect.w / 2).min(rect.h / 2);
        if r == 0 {
            self.fill_rect(rect, color);
            return;
        }

        // Center vertical band and left/right middle bands without corner checks.
        self.fill_rect(Rect::new(rect.x, rect.y + r, rect.w, rect.h - 2 * r), color);
        self.fill_rect(Rect::new(rect.x + r, rect.y, rect.w - 2 * r, r), color);
        self.fill_rect(
            Rect::new(rect.x + r, rect.y + rect.h - r, rect.w - 2 * r, r),
            color,
        );

        let r2 = r * r;
        let cx_l = rect.x + r;
        let cx_r = rect.x + rect.w - r - 1;
        let cy_t = rect.y + r;
        let cy_b = rect.y + rect.h - r - 1;

        for dy in 0..=r {
            for dx in 0..=r {
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel(cx_l - dx, cy_t - dy, color);
                    self.put_pixel(cx_r + dx, cy_t - dy, color);
                    self.put_pixel(cx_l - dx, cy_b + dy, color);
                    self.put_pixel(cx_r + dx, cy_b + dy, color);
                }
            }
        }
    }

    pub(crate) fn stroke_rounded_rect(
        &mut self,
        rect: Rect,
        radius: i32,
        thickness: i32,
        color: u32,
    ) {
        let t = thickness.max(1);
        if rect.w <= 2 * t || rect.h <= 2 * t {
            self.fill_rounded_rect(rect, radius, color);
            return;
        }
        let r = radius.max(0).min(rect.w / 2).min(rect.h / 2);
        let inner_r = (r - t).max(0);
        let r_outer_sq = r * r;
        let r_inner_sq = inner_r * inner_r;

        // Straight edges
        self.fill_rect(Rect::new(rect.x + r, rect.y, rect.w - 2 * r, t), color);
        self.fill_rect(
            Rect::new(rect.x + r, rect.y + rect.h - t, rect.w - 2 * r, t),
            color,
        );
        self.fill_rect(Rect::new(rect.x, rect.y + r, t, rect.h - 2 * r), color);
        self.fill_rect(
            Rect::new(rect.x + rect.w - t, rect.y + r, t, rect.h - 2 * r),
            color,
        );

        if r == 0 {
            return;
        }

        let cx_l = rect.x + r;
        let cx_r = rect.x + rect.w - r - 1;
        let cy_t = rect.y + r;
        let cy_b = rect.y + rect.h - r - 1;

        for dy in 0..=r {
            for dx in 0..=r {
                let d2 = dx * dx + dy * dy;
                if d2 <= r_outer_sq && d2 >= r_inner_sq {
                    self.put_pixel(cx_l - dx, cy_t - dy, color);
                    self.put_pixel(cx_r + dx, cy_t - dy, color);
                    self.put_pixel(cx_l - dx, cy_b + dy, color);
                    self.put_pixel(cx_r + dx, cy_b + dy, color);
                }
            }
        }
    }

    pub(crate) fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: u32) {
        let r = radius.max(0);
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel(cx + dx, cy + dy, color);
                }
            }
        }
    }

    pub(crate) fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u32) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        loop {
            self.put_pixel(x0, y0, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    pub(crate) fn draw_text(&mut self, x: i32, y: i32, text: &str, color: u32, scale: i32) {
        let s = scale.max(1);
        let mut cursor_x = x;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row_idx, &row_bits) in glyph.iter().enumerate() {
                let ry = y + i32::try_from(row_idx).unwrap_or(0) * s;
                for col in 0..5 {
                    if (row_bits & (1 << (4 - col))) != 0 {
                        self.fill_rect(Rect::new(cursor_x + col * s, ry, s, s), color);
                    }
                }
            }
            cursor_x += 6 * s;
        }
    }

    pub(crate) fn draw_text_centered(&mut self, rect: Rect, text: &str, color: u32, scale: i32) {
        let s = scale.max(1);
        let tw = measure_text_width(text, s);
        let th = 7 * s;
        let x = rect.x + (rect.w - tw) / 2;
        let y = rect.y + (rect.h - th) / 2;
        self.draw_text(x, y, text, color, s);
    }
}

#[must_use]
pub(crate) fn measure_text_width(text: &str, scale: i32) -> i32 {
    let s = scale.max(1);
    let count = i32::try_from(text.chars().count()).unwrap_or(0);
    if count == 0 { 0 } else { (count * 6 - 1) * s }
}

#[must_use]
pub(crate) fn blend_rgb(fg: u32, bg: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let inv = 255 - a;
    let r = (((fg >> 16) & 0xFF) * a + ((bg >> 16) & 0xFF) * inv) / 255;
    let g = (((fg >> 8) & 0xFF) * a + ((bg >> 8) & 0xFF) * inv) / 255;
    let b = ((fg & 0xFF) * a + (bg & 0xFF) * inv) / 255;
    (r << 16) | (g << 8) | b
}

/// Minimal 5x7 bitmap font covering printable ASCII. Each byte stores 5 pixels in bits 4..0.
const fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x06],
        '/' => [0x01, 0x02, 0x04, 0x04, 0x08, 0x10, 0x00],
        ':' => [0x00, 0x06, 0x06, 0x00, 0x06, 0x06, 0x00],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'c' => [0x00, 0x00, 0x0E, 0x11, 0x10, 0x11, 0x0E],
        'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        'f' => [0x06, 0x08, 0x1C, 0x08, 0x08, 0x08, 0x08],
        'g' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        'h' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        'n' => [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11],
        'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        'p' => [0x00, 0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10],
        'q' => [0x00, 0x0F, 0x11, 0x11, 0x0F, 0x01, 0x01],
        'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        't' => [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06],
        'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A],
        'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        'y' => [0x00, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        _ => [0x0E, 0x11, 0x02, 0x04, 0x04, 0x00, 0x04],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_clips_rects_safely() {
        let mut fb = Framebuffer::new(16, 16);
        fb.resize(32, 32);
        assert_eq!(fb.width(), 32);
        assert_eq!(fb.height(), 32);
        fb.clear(0x0010_2030);
        fb.fill_rect(Rect::new(-4, -4, 10, 10), 0x00FF_0000);
        assert_eq!(fb.pixels()[0], 0x00FF_0000);
        assert_eq!(fb.pixels()[6], 0x0010_2030);
    }

    #[test]
    fn rounded_rect_and_text_render_nonempty_pixels() {
        let mut fb = Framebuffer::new(120, 40);
        fb.clear(0x0000_0000);
        fb.fill_rounded_rect(Rect::new(4, 4, 80, 28), 6, 0x0022_3344);
        fb.draw_text(10, 10, "Sampler", 0x00FF_FFFF, 2);
        assert!(fb.pixels().contains(&0x0022_3344));
        assert!(fb.pixels().contains(&0x00FF_FFFF));
    }
}
