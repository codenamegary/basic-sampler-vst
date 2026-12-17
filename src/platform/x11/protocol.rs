//! Pure X11 protocol helpers: pixel format packing, XDND URI decoding, cursor maps, and dialog output parsing.

use std::ffi::CStr;

use crate::ui::UiCursor;

// Standard `<X11/cursorfont.h>` glyph indices for fallback when `libXcursor` is absent.
const XC_X_CURSOR: u32 = 0;
const XC_FLEUR: u32 = 52;
const XC_HAND1: u32 = 58;
const XC_HAND2: u32 = 60;
const XC_SB_H_DOUBLE_ARROW: u32 = 108;
const XC_SB_V_DOUBLE_ARROW: u32 = 116;
const XC_XTERM: u32 = 152;

/// Ordered freedesktop/Xcursor theme names for each non-default `UiCursor`.
#[must_use]
pub(super) const fn x11_cursor_names(cursor: UiCursor) -> &'static [&'static CStr] {
    match cursor {
        UiCursor::Default => &[],
        UiCursor::Pointer => &[c"pointer", c"hand2", c"hand1"],
        UiCursor::EwResize => &[c"ew-resize", c"col-resize", c"sb_h_double_arrow"],
        UiCursor::NsResize => &[c"ns-resize", c"row-resize", c"sb_v_double_arrow"],
        UiCursor::Grab => &[c"grab", c"openhand", c"hand1"],
        UiCursor::Grabbing => &[c"grabbing", c"closedhand", c"fleur"],
        UiCursor::Text => &[c"text", c"xterm"],
        UiCursor::NotAllowed => &[c"not-allowed", c"no-drop", c"crossed_circle"],
    }
}

/// Fallback core X11 cursor font shape (`XCreateFontCursor`), or `None` to inherit default.
#[must_use]
pub(super) const fn x11_font_cursor_shape(cursor: UiCursor) -> Option<u32> {
    match cursor {
        UiCursor::Default => None,
        UiCursor::Pointer => Some(XC_HAND2),
        UiCursor::EwResize => Some(XC_SB_H_DOUBLE_ARROW),
        UiCursor::NsResize => Some(XC_SB_V_DOUBLE_ARROW),
        UiCursor::Grab => Some(XC_HAND1),
        UiCursor::Grabbing => Some(XC_FLEUR),
        UiCursor::Text => Some(XC_XTERM),
        UiCursor::NotAllowed => Some(XC_X_CURSOR),
    }
}

/// Converts `0x00RRGGBB` software framebuffer pixels to match an X11 visual's depth and RGB masks.
///
/// For 32-bit ARGB visuals, sets bits outside the RGB masks (alpha) to opaque `1` so compositors
/// do not treat the plugin window as fully transparent.
pub(super) fn pack_pixels_for_x11(
    src: &[u32],
    depth: i32,
    red_mask: u64,
    green_mask: u64,
    blue_mask: u64,
    dst: &mut Vec<u32>,
) {
    dst.clear();
    dst.reserve(src.len());

    let standard_rgb =
        red_mask == 0x00FF_0000 && green_mask == 0x0000_FF00 && blue_mask == 0x0000_00FF;
    if standard_rgb {
        if depth == 32 {
            dst.extend(src.iter().map(|&px| px | 0xFF00_0000));
        } else {
            dst.extend_from_slice(src);
        }
        return;
    }

    let r_shift = mask_shift(red_mask);
    let g_shift = mask_shift(green_mask);
    let b_shift = mask_shift(blue_mask);
    let r_bits = mask_bits(red_mask);
    let g_bits = mask_bits(green_mask);
    let b_bits = mask_bits(blue_mask);
    let alpha_bits = if depth == 32 {
        !(red_mask | green_mask | blue_mask) as u32
    } else {
        0
    };

    for &px in src {
        let r = scale_channel((px >> 16) & 0xFF, r_bits);
        let g = scale_channel((px >> 8) & 0xFF, g_bits);
        let b = scale_channel(px & 0xFF, b_bits);
        let out = alpha_bits
            | ((r << r_shift) & (red_mask as u32))
            | ((g << g_shift) & (green_mask as u32))
            | ((b << b_shift) & (blue_mask as u32));
        dst.push(out);
    }
}

#[inline]
fn mask_shift(mask: u64) -> u32 {
    if mask == 0 { 0 } else { mask.trailing_zeros() }
}

#[inline]
fn mask_bits(mask: u64) -> u32 {
    mask.count_ones()
}

#[inline]
fn scale_channel(val8: u32, target_bits: u32) -> u32 {
    if target_bits >= 8 {
        val8 << (target_bits - 8)
    } else if target_bits == 0 {
        0
    } else {
        val8 >> (8 - target_bits)
    }
}

/// Decodes the packed `(x << 16) | (y & 0xFFFF)` root pointer coordinate from an `XdndPosition` message.
#[must_use]
pub(super) fn decode_xdnd_root_xy(packed: i64) -> (i32, i32) {
    let bits = packed.cast_unsigned();
    let x = i32::from(((bits >> 16) & 0xFFFF) as u16 as i16);
    let y = i32::from((bits & 0xFFFF) as u16 as i16);
    (x, y)
}

/// Extracts the first local filesystem path from an XDND `text/uri-list` payload.
#[must_use]
pub(super) fn parse_xdnd_uri_list(raw: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(raw).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let path_part = trimmed
            .strip_prefix("file://localhost/")
            .map(|rest| format!("/{rest}"))
            .or_else(|| trimmed.strip_prefix("file://").map(String::from));
        if let Some(encoded) = path_part
            && encoded.starts_with('/')
            && let Some(decoded) = percent_decode(&encoded)
        {
            return Some(decoded);
        }
    }
    None
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[inline]
fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Parses stdout from `zenity` or `kdialog` into a selected file path.
#[must_use]
pub(super) fn parse_file_dialog_output(stdout: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(stdout).ok()?;
    let trimmed = text.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Maps an X11 keysym and `XLookupString` bytes into a Slint `WindowEvent` key string.
#[must_use]
pub(super) fn x11_key_to_slint_text(keysym: u64, bytes: &[u8]) -> Option<String> {
    use slint::platform::Key;

    let special = match keysym {
        0xFF08 => Some(Key::Backspace),
        0xFF09 => Some(Key::Tab),
        0xFF0D | 0xFF8D => Some(Key::Return),
        0xFF1B => Some(Key::Escape),
        0xFF50 => Some(Key::Home),
        0xFF51 => Some(Key::LeftArrow),
        0xFF53 => Some(Key::RightArrow),
        0xFF57 => Some(Key::End),
        0xFFFF => Some(Key::Delete),
        _ => None,
    };
    if let Some(key) = special {
        return Some(String::from(char::from(key)));
    }
    if bytes.is_empty() {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        let filtered: String = s.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            return Some(filtered);
        }
        return None;
    }
    let latin1: String = bytes
        .iter()
        .map(|&b| char::from(b))
        .filter(|c| !c.is_control())
        .collect();
    (!latin1.is_empty()).then_some(latin1)
}

/// Attempts `xdg-open <url>` and falls back to `gio open <url>` if spawning `xdg-open` fails.
pub(super) fn open_url_with(url: &str, mut spawn: impl FnMut(&str, &[&str]) -> bool) {
    if !spawn("xdg-open", &[url]) {
        // Fallback failure is silent by design (no status pill).
        let _ = spawn("gio", &["open", url]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_24bit_and_32bit_standard_rgb_pixels() {
        let src = [0x0011_2233, 0x00AA_BBCC];
        let mut dst = Vec::new();

        pack_pixels_for_x11(&src, 24, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, &mut dst);
        assert_eq!(dst, vec![0x0011_2233, 0x00AA_BBCC]);

        pack_pixels_for_x11(&src, 32, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, &mut dst);
        assert_eq!(dst, vec![0xFF11_2233, 0xFFAA_BBCC]);
    }

    #[test]
    fn remaps_bgrx_visual_channel_masks() {
        let src = [0x0012_3456];
        let mut dst = Vec::new();

        pack_pixels_for_x11(&src, 32, 0x0000_00FF, 0x0000_FF00, 0x00FF_0000, &mut dst);
        assert_eq!(dst, vec![0xFF56_3412]);
    }

    #[test]
    fn decodes_positive_and_negative_xdnd_coordinates() {
        let pos = (1920_i64 << 16) | 540_i64;
        assert_eq!(decode_xdnd_root_xy(pos), (1920, 540));

        let neg =
            (i64::from((-200_i16).cast_unsigned()) << 16) | i64::from((-50_i16).cast_unsigned());
        assert_eq!(decode_xdnd_root_xy(neg), (-200, -50));
    }

    #[test]
    fn parses_xdnd_uri_list_with_comments_spaces_and_utf8() {
        let payload = b"# comment\r\n\r\nfile:///home/user/my%20kits/caf%C3%A9%20kick.wav\r\nfile:///second.wav\r\n";
        assert_eq!(
            parse_xdnd_uri_list(payload).as_deref(),
            Some("/home/user/my kits/caf\u{00e9} kick.wav")
        );

        let localhost = b"file://localhost/tmp/snare%2B1.wav\n";
        assert_eq!(
            parse_xdnd_uri_list(localhost).as_deref(),
            Some("/tmp/snare+1.wav")
        );

        assert_eq!(parse_xdnd_uri_list(b"https://example.com/a.wav\r\n"), None);
    }

    #[test]
    fn parses_file_dialog_stdout() {
        assert_eq!(
            parse_file_dialog_output(b"/home/user/My Sample.wav\n").as_deref(),
            Some("/home/user/My Sample.wav")
        );
        assert_eq!(parse_file_dialog_output(b"\r\n"), None);
        assert_eq!(parse_file_dialog_output(b""), None);
    }

    #[test]
    fn maps_x11_keysyms_and_printable_bytes_to_slint_text() {
        use slint::platform::Key;

        assert_eq!(
            x11_key_to_slint_text(0xFF0D, b"\r").as_deref(),
            Some(String::from(char::from(Key::Return)).as_str())
        );
        assert_eq!(
            x11_key_to_slint_text(0xFF1B, b"\x1b").as_deref(),
            Some(String::from(char::from(Key::Escape)).as_str())
        );
        assert_eq!(
            x11_key_to_slint_text(0xFF08, b"\x08").as_deref(),
            Some(String::from(char::from(Key::Backspace)).as_str())
        );
        assert_eq!(
            x11_key_to_slint_text(0xFF51, b"").as_deref(),
            Some(String::from(char::from(Key::LeftArrow)).as_str())
        );
        assert_eq!(x11_key_to_slint_text(0x0061, b"a").as_deref(), Some("a"));
        assert_eq!(x11_key_to_slint_text(0xFFE1, b""), None); // Shift modifier alone
    }

    #[test]
    fn linux_url_opener_uses_xdg_open_and_falls_back_to_gio() {
        let url = "https://example.com/wiki";

        // When xdg-open succeeds, gio is not invoked.
        let mut calls = Vec::new();
        open_url_with(url, |bin, args| {
            calls.push((
                bin.to_string(),
                args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
            ));
            true
        });
        assert_eq!(calls, vec![("xdg-open".to_string(), vec![url.to_string()])]);

        // When xdg-open fails, falls back to gio open <url>.
        let mut fallback_calls = Vec::new();
        open_url_with(url, |bin, args| {
            fallback_calls.push((
                bin.to_string(),
                args.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
            ));
            false
        });
        assert_eq!(
            fallback_calls,
            vec![
                ("xdg-open".to_string(), vec![url.to_string()]),
                ("gio".to_string(), vec!["open".to_string(), url.to_string()]),
            ]
        );
    }

    #[test]
    fn maps_every_ui_cursor_to_xcursor_names_and_core_font_shapes() {
        use crate::ui::UiCursor;

        assert_eq!(x11_font_cursor_shape(UiCursor::Default), None);
        assert!(x11_cursor_names(UiCursor::Default).is_empty());

        for cursor in UiCursor::ALL {
            if cursor == UiCursor::Default {
                continue;
            }
            assert!(
                !x11_cursor_names(cursor).is_empty(),
                "expected themed Xcursor names for {cursor:?}"
            );
            assert!(
                x11_font_cursor_shape(cursor).is_some(),
                "expected core font cursor fallback for {cursor:?}"
            );
        }

        assert_eq!(x11_font_cursor_shape(UiCursor::Pointer), Some(60)); // XC_hand2
        assert_eq!(x11_font_cursor_shape(UiCursor::EwResize), Some(108)); // XC_sb_h_double_arrow
        assert_eq!(x11_font_cursor_shape(UiCursor::NsResize), Some(116)); // XC_sb_v_double_arrow
        assert_eq!(x11_font_cursor_shape(UiCursor::Text), Some(152)); // XC_xterm
        assert!(x11_cursor_names(UiCursor::Grab).contains(&c"grab"));
        assert!(x11_cursor_names(UiCursor::Grabbing).contains(&c"grabbing"));
        assert!(x11_cursor_names(UiCursor::NotAllowed).contains(&c"not-allowed"));
    }
}
