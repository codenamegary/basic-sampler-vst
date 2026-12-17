//! Pure Win32 keyboard, cursor, dialog-code, and focus-handoff protocol logic (cross-platform testable).

use slint::platform::Key;

use crate::ui::UiCursor;

pub(crate) const IDC_ARROW: usize = 32512;
pub(crate) const IDC_IBEAM: usize = 32513;
pub(crate) const IDC_SIZEWE: usize = 32644;
pub(crate) const IDC_SIZENS: usize = 32645;
#[cfg(target_os = "windows")]
pub(crate) const IDC_SIZEALL: usize = 32646;
pub(crate) const IDC_NO: usize = 32648;
pub(crate) const IDC_HAND: usize = 32649;

const HTCLIENT: usize = 1;

/// Win32 cursor realization for a `UiCursor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Win32CursorKind {
    System(usize),
    OpenHand,
    ClosedHand,
}

/// Maps each `UiCursor` to its Win32 system cursor resource or custom hand glyph.
#[must_use]
pub(crate) const fn win32_cursor_kind(cursor: UiCursor) -> Win32CursorKind {
    match cursor {
        UiCursor::Default => Win32CursorKind::System(IDC_ARROW),
        UiCursor::Pointer => Win32CursorKind::System(IDC_HAND),
        UiCursor::EwResize => Win32CursorKind::System(IDC_SIZEWE),
        UiCursor::NsResize => Win32CursorKind::System(IDC_SIZENS),
        UiCursor::Grab => Win32CursorKind::OpenHand,
        UiCursor::Grabbing => Win32CursorKind::ClosedHand,
        UiCursor::Text => Win32CursorKind::System(IDC_IBEAM),
        UiCursor::NotAllowed => Win32CursorKind::System(IDC_NO),
    }
}

/// Returns whether a `WM_SETCURSOR` `lparam` targets the window's client area (`HTCLIENT`).
#[must_use]
pub(crate) const fn is_client_hit_test(lparam: isize) -> bool {
    (lparam.cast_unsigned() & 0xFFFF) == HTCLIENT
}

/// 16x16 monochrome cursor artwork: `.` transparent, `#` black outline, `X` white fill.
pub(crate) const OPEN_HAND_ART: [&str; 16] = [
    ".......##.......",
    "....##.##.##....",
    "....#X##X##X##..",
    "....#X##X##X#X#.",
    "....#X##X##X#X#.",
    ".##.#X##X##X#X#.",
    "#XX##XXXXXXXXX#.",
    "#XXX#XXXXXXXXX#.",
    ".#XX#XXXXXXXXX#.",
    "..#XXXXXXXXXXX#.",
    "..#XXXXXXXXXX#..",
    "...#XXXXXXXXX#..",
    "...#XXXXXXXX#...",
    "....#XXXXXXX#...",
    "....#XXXXXX#....",
    ".....######.....",
];

pub(crate) const CLOSED_HAND_ART: [&str; 16] = [
    "................",
    "................",
    "................",
    "....##.##.##....",
    "...#XX#XX#XX##..",
    "..#X##X##X##XX#.",
    "..#XXXXXXXXXXX#.",
    "..#XXXXXXXXXXX#.",
    ".#XXXXXXXXXXXX#.",
    ".#XXXXXXXXXXXX#.",
    "..#XXXXXXXXXX#..",
    "...#XXXXXXXXX#..",
    "...#XXXXXXXX#...",
    "....#XXXXXXX#...",
    "....#XXXXXX#....",
    ".....######.....",
];

/// Monochrome AND/XOR bit planes for Win32 `CreateCursor`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Win32CursorMasks {
    pub(crate) and_mask: Vec<u8>,
    pub(crate) xor_mask: Vec<u8>,
    pub(crate) hot_x: i32,
    pub(crate) hot_y: i32,
}

/// Builds 1-bit Win32 `CreateCursor` AND/XOR planes scaled to `(width, height)`, clamped to `16..=128`.
#[must_use]
pub(crate) fn build_cursor_masks(
    art: &[&str; 16],
    width: usize,
    height: usize,
) -> Win32CursorMasks {
    let w = width.clamp(16, 128);
    let h = height.clamp(16, 128);
    let row_bytes = w.div_ceil(16) * 2;
    let total = row_bytes * h;
    // Default transparent: AND = 1, XOR = 0.
    let mut and_mask = vec![0xFFu8; total];
    let mut xor_mask = vec![0x00u8; total];

    let glyph_w = (w / 2).clamp(16, w);
    let glyph_h = (h / 2).clamp(16, h);

    for y in 0..glyph_h {
        let src_y = (y * 16) / glyph_h;
        let row = art[src_y].as_bytes();
        for x in 0..glyph_w {
            let src_x = (x * 16) / glyph_w;
            let px = row.get(src_x).copied().unwrap_or(b'.');
            if px == b'.' {
                continue;
            }
            let byte_idx = y * row_bytes + (x / 8);
            let bit = 0x80u8 >> (x % 8);
            // Opaque pixel: clear AND bit.
            and_mask[byte_idx] &= !bit;
            if px == b'X' {
                // White fill: set XOR bit.
                xor_mask[byte_idx] |= bit;
            }
        }
    }

    let hot_x = i32::try_from(glyph_w / 2).unwrap_or(8);
    let hot_y = i32::try_from(glyph_h / 2).unwrap_or(8);
    Win32CursorMasks {
        and_mask,
        xor_mask,
        hot_x,
        hot_y,
    }
}

pub(crate) const DLGC_WANTARROWS: isize = 0x0001;
pub(crate) const DLGC_WANTTAB: isize = 0x0002;
pub(crate) const DLGC_WANTALLKEYS: isize = 0x0004;
pub(crate) const DLGC_WANTCHARS: isize = 0x0080;

pub(crate) const VK_BACK: usize = 0x08;
pub(crate) const VK_TAB: usize = 0x09;
pub(crate) const VK_RETURN: usize = 0x0D;
pub(crate) const VK_MENU: usize = 0x12;
pub(crate) const VK_ESCAPE: usize = 0x1B;
pub(crate) const VK_END: usize = 0x23;
pub(crate) const VK_HOME: usize = 0x24;
pub(crate) const VK_LEFT: usize = 0x25;
pub(crate) const VK_RIGHT: usize = 0x27;
pub(crate) const VK_DELETE: usize = 0x2E;

/// Returns the Win32 `WM_GETDLGCODE` flags so hosts like Cakewalk, Cubase, and Reaper
/// route all character, arrow, tab, and return keys to our active text input instead of DAW hotkeys.
#[must_use]
pub(crate) const fn win32_dlg_code(text_input_active: bool) -> isize {
    if text_input_active {
        DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTARROWS | DLGC_WANTTAB
    } else {
        0
    }
}

/// Maps Win32 virtual key codes for non-character editing keys to Slint `Key` text.
#[must_use]
pub(crate) fn win32_vk_to_slint_text(vk: usize) -> Option<String> {
    let key = match vk {
        VK_BACK => Key::Backspace,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Return,
        VK_ESCAPE => Key::Escape,
        VK_END => Key::End,
        VK_HOME => Key::Home,
        VK_LEFT => Key::LeftArrow,
        VK_RIGHT => Key::RightArrow,
        VK_DELETE => Key::Delete,
        _ => return None,
    };
    Some(String::from(char::from(key)))
}

/// Maps Win32 `WM_CHAR` UTF-16 code units to Slint text, skipping control characters.
#[must_use]
pub(crate) fn win32_char_to_slint_text(code: usize) -> Option<String> {
    let ch = char::from_u32(u32::try_from(code).ok()?)?;
    (!ch.is_control()).then(|| String::from(ch))
}

/// Returns whether a Win32 `WM_KEYDOWN` / `WM_KEYUP` message should be marked consumed (return 0)
/// rather than falling through to `DefWindowProcW` and host accelerator tables.
#[must_use]
pub(crate) const fn should_consume_win32_key_event(text_input_active: bool, vk: usize) -> bool {
    text_input_active && vk != VK_MENU
}

/// Returns whether a `WM_KILLFOCUS` transition leaves our plugin entirely (vs moving between
/// the Slint canvas HWND and its hidden Win32 `"EDIT"` focus-trap child HWND).
#[must_use]
pub(crate) const fn should_end_edit_on_kill_focus(
    new_focus_hwnd: usize,
    canvas_hwnd: usize,
    edit_hwnd: usize,
) -> bool {
    new_focus_hwnd == 0 || (new_focus_hwnd != canvas_hwnd && new_focus_hwnd != edit_hwnd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlg_code_claims_all_keys_only_when_text_input_is_active() {
        assert_eq!(win32_dlg_code(false), 0);
        let active = win32_dlg_code(true);
        assert_ne!(active & DLGC_WANTALLKEYS, 0);
        assert_ne!(active & DLGC_WANTCHARS, 0);
        assert_ne!(active & DLGC_WANTARROWS, 0);
        assert_ne!(active & DLGC_WANTTAB, 0);
    }

    #[test]
    fn maps_win32_editing_vks_and_printable_chars() {
        assert_eq!(
            win32_vk_to_slint_text(VK_RETURN).as_deref(),
            Some(String::from(char::from(Key::Return)).as_str())
        );
        assert_eq!(
            win32_vk_to_slint_text(VK_ESCAPE).as_deref(),
            Some(String::from(char::from(Key::Escape)).as_str())
        );
        assert_eq!(
            win32_vk_to_slint_text(VK_BACK).as_deref(),
            Some(String::from(char::from(Key::Backspace)).as_str())
        );
        assert_eq!(
            win32_vk_to_slint_text(VK_DELETE).as_deref(),
            Some(String::from(char::from(Key::Delete)).as_str())
        );
        assert_eq!(win32_vk_to_slint_text(usize::from(b'R')), None);

        assert_eq!(
            win32_char_to_slint_text(usize::from(b' ')).as_deref(),
            Some(" ")
        );
        assert_eq!(
            win32_char_to_slint_text(usize::from(b'K')).as_deref(),
            Some("K")
        );
        assert_eq!(win32_char_to_slint_text(0x0D), None);
        assert_eq!(win32_char_to_slint_text(0x01), None);
    }

    #[test]
    fn consumes_printable_and_space_key_events_while_typing_but_leaves_alt_and_idle_to_daw() {
        // Idle: never consume so DAW hotkeys (Space, R, M, S) stay responsive.
        assert!(!should_consume_win32_key_event(false, usize::from(b' ')));
        assert!(!should_consume_win32_key_event(false, usize::from(b'R')));

        // Active text input: consume printable keys, Space, and editing keys; keep Alt free for OS menus.
        assert!(should_consume_win32_key_event(true, usize::from(b' ')));
        assert!(should_consume_win32_key_event(true, usize::from(b'R')));
        assert!(should_consume_win32_key_event(true, VK_BACK));
        assert!(!should_consume_win32_key_event(true, VK_MENU));
    }

    #[test]
    fn kill_focus_ignores_internal_handoff_between_canvas_and_edit_trap() {
        let canvas = 0x1000;
        let edit = 0x2000;
        let host = 0x3000;
        assert!(!should_end_edit_on_kill_focus(canvas, canvas, edit));
        assert!(!should_end_edit_on_kill_focus(edit, canvas, edit));
        assert!(should_end_edit_on_kill_focus(host, canvas, edit));
        assert!(should_end_edit_on_kill_focus(0, canvas, edit));
    }

    #[test]
    fn maps_every_ui_cursor_to_win32_resource_and_decodes_client_hit_test() {
        use crate::ui::UiCursor;

        assert_eq!(
            win32_cursor_kind(UiCursor::Default),
            Win32CursorKind::System(IDC_ARROW)
        );
        assert_eq!(
            win32_cursor_kind(UiCursor::Pointer),
            Win32CursorKind::System(IDC_HAND)
        );
        assert_eq!(
            win32_cursor_kind(UiCursor::EwResize),
            Win32CursorKind::System(IDC_SIZEWE)
        );
        assert_eq!(
            win32_cursor_kind(UiCursor::NsResize),
            Win32CursorKind::System(IDC_SIZENS)
        );
        assert_eq!(win32_cursor_kind(UiCursor::Grab), Win32CursorKind::OpenHand);
        assert_eq!(
            win32_cursor_kind(UiCursor::Grabbing),
            Win32CursorKind::ClosedHand
        );
        assert_eq!(
            win32_cursor_kind(UiCursor::Text),
            Win32CursorKind::System(IDC_IBEAM)
        );
        assert_eq!(
            win32_cursor_kind(UiCursor::NotAllowed),
            Win32CursorKind::System(IDC_NO)
        );

        // Low 16 bits of WM_SETCURSOR lparam carry the hit-test code; HTCLIENT == 1.
        assert!(is_client_hit_test((0x0200 << 16) | 1));
        assert!(!is_client_hit_test((0x0200 << 16) | 2)); // HTCAPTION
        assert!(!is_client_hit_test(0)); // HTNOWHERE
    }

    #[test]
    fn hand_cursor_masks_encode_transparent_border_and_opaque_glyph() {
        for dim in [32usize, 48usize] {
            let open = build_cursor_masks(&OPEN_HAND_ART, dim, dim);
            let closed = build_cursor_masks(&CLOSED_HAND_ART, dim, dim);
            let expected_len = (dim / 8) * dim;
            assert_eq!(open.and_mask.len(), expected_len);
            assert_eq!(closed.xor_mask.len(), expected_len);
            assert!(open.hot_x > 0 && open.hot_y > 0);
            assert!(closed.hot_x > 0 && closed.hot_y > 0);

            // Top-left corner (0,0) must be transparent: AND=1, XOR=0.
            assert_eq!(open.and_mask[0] & 0x80, 0x80);
            assert_eq!(open.xor_mask[0] & 0x80, 0x00);
            assert_eq!(closed.and_mask[0] & 0x80, 0x80);
            assert_eq!(closed.xor_mask[0] & 0x80, 0x00);

            // Both glyphs must have opaque black outline pixels (AND=0, XOR=0) and white fill (AND=0, XOR=1).
            for masks in [&open, &closed] {
                let mut outline_px = 0usize;
                let mut fill_px = 0usize;
                for (&a, &x) in masks.and_mask.iter().zip(masks.xor_mask.iter()) {
                    outline_px += usize::try_from((!a & !x).count_ones()).unwrap_or(0);
                    fill_px += usize::try_from((!a & x).count_ones()).unwrap_or(0);
                }
                assert!(
                    outline_px > 20,
                    "expected black outline pixels, got {outline_px}"
                );
                assert!(fill_px > 20, "expected white fill pixels, got {fill_px}");
            }
            assert_ne!(open.and_mask, closed.and_mask);
        }

        // Extreme dimensions clamp safely to 16..=128 without overflow.
        let min_clamped = build_cursor_masks(&OPEN_HAND_ART, 0, 0);
        assert_eq!(min_clamped.and_mask.len(), (16 / 8) * 16);
        let max_clamped = build_cursor_masks(&OPEN_HAND_ART, usize::MAX, usize::MAX);
        assert_eq!(max_clamped.and_mask.len(), (128 / 8) * 128);
    }
}
