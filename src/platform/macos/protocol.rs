//! Pure macOS platform helpers: modifier decoding, cursor selectors, coordinates, file URLs, and bitmap sizing.

use std::ffi::CStr;

use crate::ui::UiCursor;

pub(super) const NS_EVENT_MODIFIER_FLAG_SHIFT: usize = 1 << 17;
pub(super) const NS_EVENT_MODIFIER_FLAG_CONTROL: usize = 1 << 18;
pub(super) const NS_EVENT_MODIFIER_FLAG_COMMAND: usize = 1 << 20;

/// Maps each `UiCursor` to its AppKit `NSCursor` class method selector.
#[must_use]
pub(super) const fn macos_cursor_selector(cursor: UiCursor) -> &'static CStr {
    match cursor {
        UiCursor::Default => c"arrowCursor",
        UiCursor::Pointer => c"pointingHandCursor",
        UiCursor::EwResize => c"resizeLeftRightCursor",
        UiCursor::NsResize => c"resizeUpDownCursor",
        UiCursor::Grab => c"openHandCursor",
        UiCursor::Grabbing => c"closedHandCursor",
        UiCursor::Text => c"IBeamCursor",
        UiCursor::NotAllowed => c"operationNotAllowedCursor",
    }
}

/// Returns whether a VST3 platform type string selects the macOS `NSView` backend.
#[must_use]
pub(super) fn is_macos_platform_type(platform_type: &[u8]) -> bool {
    platform_type == b"NSView"
}

/// Decodes AppKit `NSEventModifierFlags` into `(ctrl_held, shift_held)`.
///
/// Treats either Control or Command as `ctrl_held` so macOS users can hold Command or Control.
#[must_use]
pub(super) fn decode_modifiers(flags: usize) -> (bool, bool) {
    let ctrl = (flags & (NS_EVENT_MODIFIER_FLAG_CONTROL | NS_EVENT_MODIFIER_FLAG_COMMAND)) != 0;
    let shift = (flags & NS_EVENT_MODIFIER_FLAG_SHIFT) != 0;
    (ctrl, shift)
}

/// Converts a floating-point `NSView` point into integer pixel coordinates.
#[must_use]
pub(super) fn point_to_view_xy(x: f64, y: f64) -> (i32, i32) {
    let to_i32 = |v: f64| -> i32 {
        if !v.is_finite() {
            return 0;
        }
        v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    };
    (to_i32(x), to_i32(y))
}

/// Computes `(width, height, bytes_per_row)` for a 32-bit BGRA bitmap if dimensions are valid.
#[must_use]
pub(super) fn checked_bitmap_layout(width: i32, height: i32) -> Option<(usize, usize, usize)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let w = usize::try_from(width).ok()?;
    let h = usize::try_from(height).ok()?;
    let bytes_per_row = w.checked_mul(4)?;
    let _total_bytes = bytes_per_row.checked_mul(h)?;
    Some((w, h, bytes_per_row))
}

/// Extracts a local POSIX filesystem path from a `file://` URL string.
#[must_use]
pub(super) fn parse_file_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let encoded = trimmed
        .strip_prefix("file://localhost/")
        .map(|rest| format!("/{rest}"))
        .or_else(|| trimmed.strip_prefix("file://").map(String::from))?;
    if !encoded.starts_with('/') {
        return None;
    }
    percent_decode(&encoded)
}

/// Maps an AppKit virtual key code and `-[NSEvent characters]` string to a Slint key string.
#[must_use]
pub(super) fn macos_key_to_slint_text(key_code: u16, characters: &str) -> Option<String> {
    use slint::platform::Key;

    let special = match key_code {
        36 | 76 => Some(Key::Return),
        48 => Some(Key::Tab),
        51 => Some(Key::Backspace),
        53 => Some(Key::Escape),
        115 => Some(Key::Home),
        117 => Some(Key::Delete),
        119 => Some(Key::End),
        123 => Some(Key::LeftArrow),
        124 => Some(Key::RightArrow),
        _ => None,
    };
    if let Some(key) = special {
        return Some(String::from(char::from(key)));
    }
    let filtered: String = characters
        .chars()
        .filter(|&c| !c.is_control() && !(0xF700..=0xF8FF).contains(&(c as u32)))
        .collect();
    (!filtered.is_empty()).then_some(filtered)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_nsview_platform_type_only() {
        assert!(is_macos_platform_type(b"NSView"));
        assert!(!is_macos_platform_type(b"HWND"));
        assert!(!is_macos_platform_type(b"X11EmbedWindowID"));
        assert!(!is_macos_platform_type(b""));
    }

    #[test]
    fn decodes_control_command_and_shift_modifiers() {
        assert_eq!(decode_modifiers(0), (false, false));
        assert_eq!(decode_modifiers(1 << 19), (false, false)); // Option only
        assert_eq!(
            decode_modifiers(NS_EVENT_MODIFIER_FLAG_SHIFT),
            (false, true)
        );
        assert_eq!(
            decode_modifiers(NS_EVENT_MODIFIER_FLAG_CONTROL),
            (true, false)
        );
        assert_eq!(
            decode_modifiers(NS_EVENT_MODIFIER_FLAG_COMMAND),
            (true, false)
        );
        assert_eq!(
            decode_modifiers(NS_EVENT_MODIFIER_FLAG_COMMAND | NS_EVENT_MODIFIER_FLAG_SHIFT),
            (true, true)
        );
    }

    #[test]
    fn converts_floating_point_view_coordinates() {
        assert_eq!(point_to_view_xy(12.4, 99.6), (12, 100));
        assert_eq!(point_to_view_xy(-3.2, -7.8), (-3, -8));
        assert_eq!(point_to_view_xy(f64::NAN, f64::INFINITY), (0, 0));
    }

    #[test]
    fn validates_bitmap_dimensions_and_stride() {
        assert_eq!(checked_bitmap_layout(1020, 640), Some((1020, 640, 4080)));
        assert_eq!(checked_bitmap_layout(0, 640), None);
        assert_eq!(checked_bitmap_layout(1020, -1), None);
    }

    #[test]
    fn decodes_percent_encoded_file_urls() {
        assert_eq!(
            parse_file_url("file:///Users/alice/My%20Kits/caf%C3%A9%20kick.wav").as_deref(),
            Some("/Users/alice/My Kits/caf\u{00e9} kick.wav")
        );
        assert_eq!(
            parse_file_url("file://localhost/tmp/snare%2B1.wav").as_deref(),
            Some("/tmp/snare+1.wav")
        );
        assert_eq!(parse_file_url("https://example.com/a.wav"), None);
        assert_eq!(parse_file_url(""), None);
    }

    #[test]
    fn maps_macos_keycodes_and_characters_to_slint_text() {
        use slint::platform::Key;

        assert_eq!(
            macos_key_to_slint_text(36, "\r").as_deref(),
            Some(String::from(char::from(Key::Return)).as_str())
        );
        assert_eq!(
            macos_key_to_slint_text(53, "\x1b").as_deref(),
            Some(String::from(char::from(Key::Escape)).as_str())
        );
        assert_eq!(
            macos_key_to_slint_text(51, "\x7f").as_deref(),
            Some(String::from(char::from(Key::Backspace)).as_str())
        );
        assert_eq!(
            macos_key_to_slint_text(123, "\u{F702}").as_deref(),
            Some(String::from(char::from(Key::LeftArrow)).as_str())
        );
        assert_eq!(macos_key_to_slint_text(0, "a").as_deref(), Some("a"));
        assert_eq!(macos_key_to_slint_text(0x7A, "\u{F704}"), None); // F1 ignored
    }

    #[test]
    fn maps_every_ui_cursor_to_nscursor_selector() {
        use crate::ui::UiCursor;

        assert_eq!(macos_cursor_selector(UiCursor::Default), c"arrowCursor");
        assert_eq!(
            macos_cursor_selector(UiCursor::Pointer),
            c"pointingHandCursor"
        );
        assert_eq!(
            macos_cursor_selector(UiCursor::EwResize),
            c"resizeLeftRightCursor"
        );
        assert_eq!(
            macos_cursor_selector(UiCursor::NsResize),
            c"resizeUpDownCursor"
        );
        assert_eq!(macos_cursor_selector(UiCursor::Grab), c"openHandCursor");
        assert_eq!(
            macos_cursor_selector(UiCursor::Grabbing),
            c"closedHandCursor"
        );
        assert_eq!(macos_cursor_selector(UiCursor::Text), c"IBeamCursor");
        assert_eq!(
            macos_cursor_selector(UiCursor::NotAllowed),
            c"operationNotAllowedCursor"
        );
    }
}
