//! Pure macOS platform helpers: modifier decoding, coordinates, file URLs, and bitmap sizing.

pub(super) const NS_EVENT_MODIFIER_FLAG_SHIFT: usize = 1 << 17;
pub(super) const NS_EVENT_MODIFIER_FLAG_CONTROL: usize = 1 << 18;
pub(super) const NS_EVENT_MODIFIER_FLAG_COMMAND: usize = 1 << 20;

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
}
