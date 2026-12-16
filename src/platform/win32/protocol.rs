//! Pure Win32 keyboard, dialog-code, and focus-handoff protocol logic (cross-platform testable).

use slint::platform::Key;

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
}
