//! Zero-dependency Win32 child window host for `ViewSurface`.

mod ffi;
mod protocol;

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{Arc, Once};

use ffi::{
    BeginPaint, BitmapInfo, BitmapInfoHeader, CLASS_NAME, CS_HREDRAW, CS_OWNDC, CS_VREDRAW,
    CallWindowProcW, CreateCursor, CreateWindowExW, DIB_RGB_COLORS, DefWindowProcW, DestroyCursor,
    DestroyWindow, DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, EDIT_CLASS_NAME,
    ES_AUTOHSCROLL, EndPaint, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GWLP_USERDATA, GWLP_WNDPROC, GetAsyncKeyState,
    GetFocus, GetModuleHandleExW, GetOpenFileNameW, GetParent, GetSystemMetrics, GetWindowLongPtrW,
    Hcursor, Hdrop, Hinstance, Hwnd, IDC_ARROW, InvalidateRect, IsWindow, KillTimer, LoadCursorW,
    MK_CONTROL, MK_SHIFT, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPEN_VERB,
    OpenFileNameW, PaintStruct, PostMessageW, RegisterClassExW, ReleaseCapture, SM_CXCURSOR,
    SM_CYCURSOR, SRCCOPY, SW_HIDE, SW_SHOWNA, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER,
    SetCapture, SetCursor, SetFocus, SetTimer, SetWindowLongPtrW, SetWindowPos, ShellExecuteW,
    ShowWindow, StretchDIBits, TIMER_ID, TIMER_INTERVAL_MS, TME_LEAVE, TrackMouseEvent, VK_CONTROL,
    VK_SHIFT, WM_APP_OPEN_URL, WM_CAPTURECHANGED, WM_CHAR, WM_DROPFILES, WM_ERASEBKGND,
    WM_GETDLGCODE, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSELEAVE,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETFOCUS, WM_TIMER, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_ACCEPTFILES, WS_VISIBLE, WinPoint, WndClassExW,
};
use protocol::{
    CLOSED_HAND_ART, IDC_SIZEALL, OPEN_HAND_ART, Win32CursorKind, build_cursor_masks,
    is_client_hit_test, should_consume_win32_key_event, should_end_edit_on_kill_focus,
    win32_char_to_slint_text, win32_cursor_kind, win32_dlg_code, win32_vk_to_slint_text,
};

use crate::bridge::SharedAudioBridge;
use crate::ui::{UiCursor, ViewSurface};

#[must_use]
pub(crate) fn is_platform_type_supported(platform_type: &[u8]) -> bool {
    platform_type == b"HWND"
}

/// Opens `url` in the default browser on the UI thread, ignoring failures silently.
pub(crate) fn open_url(url: &str) {
    let mut wide_url = Vec::with_capacity(url.len() + 1);
    wide_url.extend(url.encode_utf16());
    wide_url.push(0);
    // SAFETY: `OPEN_VERB` and `wide_url` are valid null-terminated UTF-16 strings;
    // `ShellExecuteW` accepts null `hwnd`, parameters, and directory, and is called on the UI thread.
    // Failure is silent by design (no status pill).
    let _ = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            OPEN_VERB.as_ptr(),
            wide_url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
}

struct Win32CursorCache {
    handles: [Hcursor; UiCursor::COUNT],
    owned_open_hand: Hcursor,
    owned_closed_hand: Hcursor,
}

impl Win32CursorCache {
    fn new() -> Self {
        let h_instance = dll_hinstance();
        let mut cache = Self {
            handles: [ptr::null_mut(); UiCursor::COUNT],
            owned_open_hand: ptr::null_mut(),
            owned_closed_hand: ptr::null_mut(),
        };
        // SAFETY: `h_instance` is the live module handle returned by `dll_hinstance()`.
        cache.owned_open_hand = unsafe { create_hand_cursor(h_instance, &OPEN_HAND_ART) };
        // SAFETY: `h_instance` is the live module handle returned by `dll_hinstance()`.
        cache.owned_closed_hand = unsafe { create_hand_cursor(h_instance, &CLOSED_HAND_ART) };

        // SAFETY: `IDC_SIZEALL` is a standard integer cursor resource passed to `LoadCursorW`.
        let fallback_move = unsafe { LoadCursorW(ptr::null_mut(), IDC_SIZEALL as *const u16) };

        for cursor in UiCursor::ALL {
            let handle = match win32_cursor_kind(cursor) {
                Win32CursorKind::System(id) => {
                    // SAFETY: `id` is a standard Win32 `IDC_*` integer resource constant.
                    unsafe { LoadCursorW(ptr::null_mut(), id as *const u16) }
                }
                Win32CursorKind::OpenHand => {
                    if cache.owned_open_hand.is_null() {
                        fallback_move
                    } else {
                        cache.owned_open_hand
                    }
                }
                Win32CursorKind::ClosedHand => {
                    if cache.owned_closed_hand.is_null() {
                        fallback_move
                    } else {
                        cache.owned_closed_hand
                    }
                }
            };
            cache.handles[cursor.index()] = handle;
        }
        cache
    }

    #[inline]
    fn handle(&self, cursor: UiCursor) -> Hcursor {
        self.handles[cursor.index()]
    }
}

impl Drop for Win32CursorCache {
    fn drop(&mut self) {
        for slot in [&mut self.owned_open_hand, &mut self.owned_closed_hand] {
            if !slot.is_null() {
                // SAFETY: Handle was created by `CreateCursor` and is destroyed once on drop.
                unsafe { DestroyCursor(*slot) };
                *slot = ptr::null_mut();
            }
        }
        self.handles.fill(ptr::null_mut());
    }
}

/// # Safety
/// `h_instance` must be a valid module `HINSTANCE` for this DLL.
unsafe fn create_hand_cursor(h_instance: Hinstance, art: &[&str; 16]) -> Hcursor {
    // SAFETY: `GetSystemMetrics` with `SM_CXCURSOR` returns the system cursor width in pixels.
    let cx = unsafe { GetSystemMetrics(SM_CXCURSOR) };
    // SAFETY: `GetSystemMetrics` with `SM_CYCURSOR` returns the system cursor height in pixels.
    let cy = unsafe { GetSystemMetrics(SM_CYCURSOR) };
    let width = usize::try_from(cx).unwrap_or(32).clamp(16, 128);
    let height = usize::try_from(cy).unwrap_or(32).clamp(16, 128);
    let masks = build_cursor_masks(art, width, height);
    let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
        return ptr::null_mut();
    };
    // SAFETY: Caller guarantees `h_instance` is valid; `masks.and_mask` and `masks.xor_mask`
    // are sized to `row_bytes * height` matching `(w, h)`.
    unsafe {
        CreateCursor(
            h_instance,
            masks.hot_x,
            masks.hot_y,
            w,
            h,
            masks.and_mask.as_ptr(),
            masks.xor_mask.as_ptr(),
        )
    }
}

/// Shared UI-thread window state stored in `GWLP_USERDATA` for both the Slint canvas HWND
/// and the hidden native `"EDIT"` child HWND used to trap DAW hotkeys during text entry.
struct Win32WindowState {
    hwnd: Hwnd,
    edit_hwnd: Hwnd,
    orig_edit_proc: usize,
    prev_focus: Hwnd,
    text_focus_active: bool,
    tracking_mouse_leave: bool,
    active_cursor: UiCursor,
    cursors: Win32CursorCache,
    surface: ViewSurface,
}

pub(crate) struct NativeWindow {
    hwnd: Hwnd,
    state_ptr: *mut Win32WindowState,
}

// SAFETY: `NativeWindow` is only accessed on the DAW UI thread per VST3 `IPlugView` contract.
unsafe impl Send for NativeWindow {}

impl NativeWindow {
    pub(crate) fn create(
        parent: *mut c_void,
        _frame: *mut c_void,
        width: i32,
        height: i32,
        bridge: Arc<SharedAudioBridge>,
    ) -> Option<Self> {
        let h_instance = dll_hinstance();
        register_window_class(h_instance);

        let surface = ViewSurface::new(width, height, bridge)?;

        // SAFETY: `CLASS_NAME` is a registered UTF-16 null-terminated class name and
        // `parent` is a valid Win32 parent HWND provided by the VST3 host.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_ACCEPTFILES,
                CLASS_NAME.as_ptr(),
                ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                width,
                height,
                parent,
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            )
        };

        if hwnd.is_null() {
            return None;
        }

        // Create an off-screen native Win32 "EDIT" child control inside `hwnd`.
        // Hosts like Cakewalk inspect `GetClassName(GetFocus()) == "Edit"` and `WM_GETDLGCODE`
        // to suspend global DAW hotkeys while typing into plugin text inputs.
        // SAFETY: `EDIT_CLASS_NAME` is the built-in Win32 EDIT class and `hwnd` is live.
        let edit_hwnd = unsafe {
            CreateWindowExW(
                0,
                EDIT_CLASS_NAME.as_ptr(),
                ptr::null(),
                WS_CHILD | ES_AUTOHSCROLL,
                -16,
                -16,
                1,
                1,
                hwnd,
                ptr::null_mut(),
                h_instance,
                ptr::null_mut(),
            )
        };

        let state_ptr = Box::into_raw(Box::new(Win32WindowState {
            hwnd,
            edit_hwnd,
            orig_edit_proc: 0,
            prev_focus: ptr::null_mut(),
            text_focus_active: false,
            tracking_mouse_leave: false,
            active_cursor: UiCursor::Default,
            cursors: Win32CursorCache::new(),
            surface,
        }));

        // SAFETY: `hwnd` and `edit_hwnd` are newly created child windows on this UI thread,
        // and `state_ptr` stays valid until detached in `destroy`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            if !edit_hwnd.is_null() {
                SetWindowLongPtrW(edit_hwnd, GWLP_USERDATA, state_ptr as isize);
                let prev_proc = SetWindowLongPtrW(
                    edit_hwnd,
                    GWLP_WNDPROC,
                    (edit_wnd_proc as *const () as usize).cast_signed(),
                );
                (*state_ptr).orig_edit_proc = prev_proc.cast_unsigned();
            }
            DragAcceptFiles(hwnd, 1);
            SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, ptr::null());
            InvalidateRect(hwnd, ptr::null(), 0);
        }

        Some(Self { hwnd, state_ptr })
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        if self.hwnd.is_null() || self.state_ptr.is_null() {
            return;
        }
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        state.surface.resize(w, h);

        // SAFETY: `hwnd` is a live child window owned by this `NativeWindow`.
        unsafe {
            SetWindowPos(
                self.hwnd,
                ptr::null_mut(),
                0,
                0,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(self.hwnd, ptr::null(), 0);
        }
    }

    #[must_use]
    pub(crate) fn is_text_input_active(&self) -> bool {
        if self.hwnd.is_null() || self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        unsafe { (*self.state_ptr).surface.is_text_input_active() }
    }

    pub(crate) fn on_key_pressed(&mut self, text: &str) -> bool {
        if self.hwnd.is_null() || self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_pressed(text);
        if consumed {
            // SAFETY: `state` and `self.hwnd` are live on the UI thread.
            unsafe {
                sync_text_input_focus(state);
                invalidate(self.hwnd);
            }
        }
        consumed
    }

    pub(crate) fn on_key_released(&mut self, text: &str) -> bool {
        if self.hwnd.is_null() || self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_released(text);
        if consumed {
            // SAFETY: `state` and `self.hwnd` are live on the UI thread.
            unsafe {
                sync_text_input_focus(state);
                invalidate(self.hwnd);
            }
        }
        consumed
    }

    pub(crate) fn on_focus_lost(&mut self) {
        if self.hwnd.is_null() || self.state_ptr.is_null() {
            return;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let changed = state.surface.on_focus_lost();
        // SAFETY: `state` and `self.hwnd` are live on the UI thread.
        unsafe {
            release_edit_focus_trap_without_stealing(state);
            if changed {
                invalidate(self.hwnd);
            }
        }
    }

    pub(crate) fn destroy(&mut self) {
        if !self.hwnd.is_null() {
            // SAFETY: Detach `GWLP_USERDATA` and restore the subclassed edit proc before
            // destroying windows so neither `wnd_proc` nor `edit_wnd_proc` can access `state_ptr`.
            unsafe {
                if !self.state_ptr.is_null() {
                    let state = &mut *self.state_ptr;
                    if !state.edit_hwnd.is_null() {
                        SetWindowLongPtrW(state.edit_hwnd, GWLP_USERDATA, 0);
                        if state.orig_edit_proc != 0 {
                            SetWindowLongPtrW(
                                state.edit_hwnd,
                                GWLP_WNDPROC,
                                state.orig_edit_proc.cast_signed(),
                            );
                        }
                        state.edit_hwnd = ptr::null_mut();
                    }
                }
                KillTimer(self.hwnd, TIMER_ID);
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
            self.hwnd = ptr::null_mut();
        }
        if !self.state_ptr.is_null() {
            // SAFETY: Both HWNDs are detached/destroyed, so `state_ptr` is uniquely owned here.
            // Dropping `Win32WindowState` releases `Win32CursorCache` via its `Drop` impl.
            unsafe { drop(Box::from_raw(self.state_ptr)) };
            self.state_ptr = ptr::null_mut();
        }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn dll_hinstance() -> Hinstance {
    let mut module: Hinstance = ptr::null_mut();
    let addr = dll_hinstance as *const () as *const u16;
    // SAFETY: Passing `FROM_ADDRESS | UNCHANGED_REFCOUNT` with a function pointer in this DLL
    // returns our module HINSTANCE without altering the DLL reference count.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            addr,
            &mut module,
        );
    }
    module
}

fn register_window_class(h_instance: Hinstance) {
    static REGISTER_ONCE: Once = Once::new();
    REGISTER_ONCE.call_once(|| {
        // SAFETY: `IDC_ARROW` is a standard integer cursor resource passed to `LoadCursorW`.
        let cursor = unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW as *const u16) };
        let wc = WndClassExW {
            cb_size: u32::try_from(size_of::<WndClassExW>()).unwrap_or(80),
            style: CS_HREDRAW | CS_VREDRAW | CS_OWNDC,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: ptr::null_mut(),
            h_cursor: cursor,
            hbr_background: ptr::null_mut(),
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: CLASS_NAME.as_ptr(),
            h_icon_sm: ptr::null_mut(),
        };
        // SAFETY: `wc` is fully initialized with a static null-terminated `CLASS_NAME`.
        unsafe {
            RegisterClassExW(&wc);
        }
    });
}

#[inline]
fn decode_mouse_xy(lparam: isize) -> (i32, i32) {
    let bits = lparam.cast_unsigned();
    let x = i32::from((bits & 0xFFFF) as u16 as i16);
    let y = i32::from(((bits >> 16) & 0xFFFF) as u16 as i16);
    (x, y)
}

#[inline]
fn is_ctrl_down() -> bool {
    // SAFETY: `GetAsyncKeyState` is safe to call with standard Win32 virtual key codes.
    let key_state = unsafe { GetAsyncKeyState(VK_CONTROL) };
    (key_state.cast_unsigned() & 0x8000) != 0
}

#[inline]
fn is_shift_down() -> bool {
    // SAFETY: `GetAsyncKeyState` is safe to call with standard Win32 virtual key codes.
    let key_state = unsafe { GetAsyncKeyState(VK_SHIFT) };
    (key_state.cast_unsigned() & 0x8000) != 0
}

fn open_wav_file_dialog(owner: Hwnd) -> Option<String> {
    let filter: Vec<u16> = "WAV Audio (*.wav)\0*.wav\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Load WAV Sample\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 1024];

    let mut ofn = OpenFileNameW {
        l_struct_size: u32::try_from(size_of::<OpenFileNameW>()).unwrap_or(152),
        hwnd_owner: owner,
        h_instance: ptr::null_mut(),
        lpstr_filter: filter.as_ptr(),
        lpstr_custom_filter: ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: u32::try_from(file_buf.len()).unwrap_or(1024),
        lpstr_file_title: ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: ptr::null(),
        lpstr_title: title.as_ptr(),
        flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: ptr::null(),
        l_cust_data: 0,
        lpfn_hook: ptr::null(),
        lp_template_name: ptr::null(),
        pv_reserved: ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    // SAFETY: `ofn` points to live UTF-16 buffers for the duration of the modal dialog call.
    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let len = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    Some(String::from_utf16_lossy(&file_buf[..len]))
}

#[inline]
unsafe fn invalidate(hwnd: Hwnd) {
    // SAFETY: Caller passes a valid live `hwnd`; request repaint without background erase.
    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

/// Applies `state.surface.cursor()` to the Win32 thread cursor immediately when it changes.
fn sync_cursor(state: &mut Win32WindowState) {
    let next = state.surface.cursor();
    if next != state.active_cursor {
        state.active_cursor = next;
        let handle = state.cursors.handle(next);
        if !handle.is_null() {
            // SAFETY: `handle` is a valid Win32 `HCURSOR` owned or shared for this UI thread.
            unsafe { SetCursor(handle) };
        }
    }
}

/// Requests a one-shot `WM_MOUSELEAVE` notification for `state.hwnd` so hover and cursor reset on exit.
fn ensure_mouse_leave_tracking(state: &mut Win32WindowState) {
    if state.tracking_mouse_leave || state.hwnd.is_null() {
        return;
    }
    let mut tme = TrackMouseEvent {
        cb_size: u32::try_from(size_of::<TrackMouseEvent>()).unwrap_or(24),
        dw_flags: TME_LEAVE,
        hwnd_track: state.hwnd,
        dw_hover_time: 0,
    };
    // SAFETY: `tme` is fully initialized with `cb_size == size_of::<TrackMouseEvent>()` and `state.hwnd` is live.
    if unsafe { TrackMouseEvent(&mut tme) } != 0 {
        state.tracking_mouse_leave = true;
    }
}

/// Synchronizes Win32 keyboard focus with Slint's active text-input state by focusing
/// our off-screen native `"EDIT"` child HWND while typing and restoring host focus when done.
unsafe fn sync_text_input_focus(state: &mut Win32WindowState) {
    let target = if state.edit_hwnd.is_null() {
        state.hwnd
    } else {
        state.edit_hwnd
    };
    let active = state.surface.is_text_input_active();

    if active {
        if !state.text_focus_active {
            state.text_focus_active = true;
            if !state.edit_hwnd.is_null() {
                // SAFETY: `state.edit_hwnd` is a live child window of `state.hwnd`.
                unsafe { ShowWindow(state.edit_hwnd, SW_SHOWNA) };
            }
        }
        // SAFETY: `GetFocus` and `SetFocus` are safe UI-thread Win32 calls on live HWNDs.
        let current = unsafe { GetFocus() };
        if current != target {
            // SAFETY: `target` is live and visible.
            let prev = unsafe { SetFocus(target) };
            if !prev.is_null() && prev != state.hwnd && prev != state.edit_hwnd {
                state.prev_focus = prev;
            }
        }
    } else if state.text_focus_active {
        state.text_focus_active = false;
        // SAFETY: `GetFocus` and `IsWindow` are safe Win32 UI-thread queries.
        let current = unsafe { GetFocus() };
        let restore_target = if !state.prev_focus.is_null()
            // SAFETY: `IsWindow` validates that the cached host HWND is still alive.
            && unsafe { IsWindow(state.prev_focus) } != 0
        {
            state.prev_focus
        } else {
            // SAFETY: `state.hwnd` is live.
            unsafe { GetParent(state.hwnd) }
        };
        state.prev_focus = ptr::null_mut();

        if (current == state.edit_hwnd || current == state.hwnd) && !restore_target.is_null() {
            // SAFETY: `restore_target` is a live host HWND so DAW shortcuts resume immediately.
            unsafe { SetFocus(restore_target) };
        }
        if !state.edit_hwnd.is_null() {
            // SAFETY: `state.edit_hwnd` is live; hide it so it stays out of focus traversal.
            unsafe { ShowWindow(state.edit_hwnd, SW_HIDE) };
        }
    }
}

/// Hides the `"EDIT"` focus trap after focus moved to an external window without stealing focus back.
unsafe fn release_edit_focus_trap_without_stealing(state: &mut Win32WindowState) {
    state.text_focus_active = false;
    state.prev_focus = ptr::null_mut();
    if !state.edit_hwnd.is_null() {
        // SAFETY: `state.edit_hwnd` is live.
        unsafe { ShowWindow(state.edit_hwnd, SW_HIDE) };
    }
}

/// Handles `WM_KEYDOWN`, `WM_KEYUP`, and `WM_CHAR` identically for both `hwnd` and `edit_hwnd`.
/// Returns `Some(0)` when consumed so hosts do not run global DAW accelerators.
unsafe fn handle_key_message(
    state: &mut Win32WindowState,
    msg: u32,
    wparam: usize,
) -> Option<isize> {
    let active_before = state.surface.is_text_input_active();
    match msg {
        WM_KEYDOWN => {
            if let Some(text) = win32_vk_to_slint_text(wparam)
                && state.surface.on_key_pressed(&text)
            {
                // SAFETY: `state` and `state.hwnd` are live.
                unsafe {
                    sync_text_input_focus(state);
                    invalidate(state.hwnd);
                }
                return Some(0);
            }
            should_consume_win32_key_event(active_before, wparam).then_some(0)
        }
        WM_KEYUP => {
            if let Some(text) = win32_vk_to_slint_text(wparam)
                && state.surface.on_key_released(&text)
            {
                // SAFETY: `state` and `state.hwnd` are live.
                unsafe {
                    sync_text_input_focus(state);
                    invalidate(state.hwnd);
                }
                return Some(0);
            }
            should_consume_win32_key_event(active_before, wparam).then_some(0)
        }
        WM_CHAR => {
            if let Some(text) = win32_char_to_slint_text(wparam)
                && state.surface.on_key_pressed(&text)
            {
                let _ = state.surface.on_key_released(&text);
                // SAFETY: `state` and `state.hwnd` are live.
                unsafe {
                    sync_text_input_focus(state);
                    invalidate(state.hwnd);
                }
                return Some(0);
            }
            // Suppress native EDIT control default beeps for Return/Escape/Ctrl+char while active.
            active_before.then_some(0)
        }
        _ => None,
    }
}

unsafe extern "system" fn edit_wnd_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    // SAFETY: `GWLP_USERDATA` holds either 0 or our live `*mut Win32WindowState`.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Win32WindowState;
    if state_ptr.is_null() {
        // SAFETY: Forward messages before attachment or after detachment to Win32 default handler.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `state_ptr` is non-null and valid for the lifetime of `hwnd` on the UI thread.
    let state = unsafe { &mut *state_ptr };
    let orig_proc = state.orig_edit_proc;

    match msg {
        WM_GETDLGCODE => win32_dlg_code(state.surface.is_text_input_active()),
        WM_KEYDOWN | WM_KEYUP | WM_CHAR => {
            // SAFETY: `state` is live on the UI thread.
            if let Some(res) = unsafe { handle_key_message(state, msg, wparam) } {
                return res;
            }
            // Swallow control chars (e.g. trailing WM_CHAR 0x0D/0x1B right after Enter/Escape)
            // so the hidden native EDIT control never emits a system beep.
            if msg == WM_CHAR {
                return 0;
            }
            if orig_proc != 0 {
                // SAFETY: `orig_proc` is the saved Win32 EDIT window procedure for `hwnd`.
                unsafe { CallWindowProcW(orig_proc, hwnd, msg, wparam, lparam) }
            } else {
                // SAFETY: Fallback to default Win32 window proc.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
        WM_KILLFOCUS => {
            if should_end_edit_on_kill_focus(wparam, state.hwnd as usize, state.edit_hwnd as usize)
            {
                let changed = state.surface.on_focus_lost();
                // SAFETY: `state` and `state.hwnd` are live.
                unsafe {
                    release_edit_focus_trap_without_stealing(state);
                    if changed {
                        invalidate(state.hwnd);
                    }
                }
            }
            0
        }
        _ => {
            if orig_proc != 0 {
                // SAFETY: `orig_proc` is the saved Win32 EDIT window procedure for `hwnd`.
                unsafe { CallWindowProcW(orig_proc, hwnd, msg, wparam, lparam) }
            } else {
                // SAFETY: Fallback to default Win32 window proc.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: `GWLP_USERDATA` holds either 0 or our live `*mut Win32WindowState`.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Win32WindowState;
    if state_ptr.is_null() {
        // SAFETY: Forward messages before attachment or after detachment to Win32 default handler.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_APP_OPEN_URL {
        // Take the queued URL and release `&mut Win32WindowState` before calling `ShellExecuteW`,
        // which pumps nested Win32 messages (`WM_TIMER`, `WM_PAINT`, `WM_KILLFOCUS`) on this thread.
        let url = {
            // SAFETY: `state_ptr` is non-null and valid on the UI thread prior to `ShellExecuteW`.
            let state = unsafe { &mut *state_ptr };
            state.surface.take_pending_url()
        };
        if let Some(url) = url {
            open_url(url);
        }
        return 0;
    }
    if msg == WM_LBUTTONUP {
        // Release capture before borrowing `state_ptr` because `ReleaseCapture` synchronously
        // dispatches `WM_CAPTURECHANGED` back into `wnd_proc`.
        // SAFETY: Matches `SetCapture` acquired on `WM_LBUTTONDOWN`.
        unsafe { ReleaseCapture() };
        // Re-read `GWLP_USERDATA` in case `WM_CAPTURECHANGED` detached the window.
        // SAFETY: `GWLP_USERDATA` holds either 0 or our live `*mut Win32WindowState`.
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Win32WindowState;
        if state_ptr.is_null() {
            return 0;
        }
        // SAFETY: `state_ptr` is non-null and valid on the UI thread.
        let state = unsafe { &mut *state_ptr };
        let dirty = state.surface.on_mouse_up();
        sync_cursor(state);
        let has_url = state.surface.has_pending_url();
        // SAFETY: Claim or release native `"EDIT"` keyboard focus to match text-input state.
        unsafe { sync_text_input_focus(state) };
        if dirty {
            // SAFETY: `hwnd` is valid.
            unsafe { invalidate(hwnd) };
        }
        if has_url {
            // SAFETY: `hwnd` is live; `WM_APP_OPEN_URL` runs top-level after this message returns.
            // Failure is silent by design (no status pill).
            let _ = unsafe { PostMessageW(hwnd, WM_APP_OPEN_URL, 0, 0) };
        }
        return 0;
    }
    // SAFETY: `state_ptr` is non-null and valid for the lifetime of `hwnd` on the UI thread.
    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_SETCURSOR => {
            if is_client_hit_test(lparam) {
                state.active_cursor = state.surface.cursor();
                let handle = state.cursors.handle(state.active_cursor);
                if !handle.is_null() {
                    // SAFETY: `handle` is a valid Win32 `HCURSOR` on this UI thread.
                    unsafe { SetCursor(handle) };
                    return 1;
                }
            }
            // SAFETY: Forward non-client hit tests (host borders/title bar) to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_GETDLGCODE => win32_dlg_code(state.surface.is_text_input_active()),
        WM_SETFOCUS => {
            if state.surface.is_text_input_active() && !state.edit_hwnd.is_null() {
                // SAFETY: Forward focus into our native `"EDIT"` trap whenever text input is active.
                unsafe { sync_text_input_focus(state) };
            }
            0
        }
        WM_PAINT => {
            let (pixels, w, h) = state.surface.present_pixels();
            let mut ps = PaintStruct::default();
            // SAFETY: `BeginPaint` / `EndPaint` pair is required by Win32 inside `WM_PAINT`.
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                if w > 0 && h > 0 {
                    let bmi = BitmapInfo {
                        bmi_header: BitmapInfoHeader {
                            bi_size: u32::try_from(size_of::<BitmapInfoHeader>()).unwrap_or(40),
                            bi_width: w,
                            bi_height: -h, // negative height = top-down DIB
                            bi_planes: 1,
                            bi_bit_count: 32,
                            bi_compression: 0,
                            bi_size_image: 0,
                            bi_x_pels_per_meter: 0,
                            bi_y_pels_per_meter: 0,
                            bi_clr_used: 0,
                            bi_clr_important: 0,
                        },
                        bmi_colors: [0],
                    };
                    // SAFETY: `pixels` contains `w * h` 32-bit pixels matching `bmi`.
                    unsafe {
                        StretchDIBits(
                            hdc,
                            0,
                            0,
                            w,
                            h,
                            0,
                            0,
                            w,
                            h,
                            pixels.as_ptr().cast::<c_void>(),
                            &bmi,
                            DIB_RGB_COLORS,
                            SRCCOPY,
                        );
                    }
                }
                // SAFETY: Matches `BeginPaint` above.
                unsafe { EndPaint(hwnd, &ps) };
            }
            0
        }
        WM_TIMER => {
            if state.surface.on_timer(is_ctrl_down()) {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_MOUSEMOVE => {
            ensure_mouse_leave_tracking(state);
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            let dirty = state.surface.on_mouse_move(x, y, ctrl);
            sync_cursor(state);
            if dirty {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse_leave = false;
            let dirty = state.surface.on_mouse_leave();
            sync_cursor(state);
            if dirty {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            let shift = (wparam & MK_SHIFT) != 0 || is_shift_down();
            let result = state.surface.on_mouse_down(x, y, ctrl, shift);
            sync_cursor(state);
            // SAFETY: Synchronize edit focus trap if clicking outside committed/cancelled an edit.
            unsafe { sync_text_input_focus(state) };
            if result.open_file_dialog {
                if let Some(path) = open_wav_file_dialog(hwnd)
                    && state.surface.load_file_into_selected_pad(&path)
                {
                    // SAFETY: `hwnd` is valid.
                    unsafe { invalidate(hwnd) };
                }
            } else {
                // SAFETY: Capture mouse input during drag/hold interactions.
                unsafe { SetCapture(hwnd) };
                if result.dirty {
                    // SAFETY: `hwnd` is valid.
                    unsafe { invalidate(hwnd) };
                }
            }
            0
        }
        WM_KEYDOWN | WM_KEYUP | WM_CHAR => {
            // SAFETY: `state` is live on the UI thread.
            if let Some(res) = unsafe { handle_key_message(state, msg, wparam) } {
                return res;
            }
            // SAFETY: Forward unhandled keys to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KILLFOCUS => {
            if should_end_edit_on_kill_focus(wparam, state.hwnd as usize, state.edit_hwnd as usize)
            {
                let changed = state.surface.on_focus_lost();
                // SAFETY: `state` and `hwnd` are live.
                unsafe {
                    release_edit_focus_trap_without_stealing(state);
                    if changed {
                        invalidate(hwnd);
                    }
                }
            }
            0
        }
        WM_CAPTURECHANGED => {
            let dirty = state.surface.on_mouse_up();
            sync_cursor(state);
            let has_url = state.surface.has_pending_url();
            if dirty {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            if has_url {
                // SAFETY: `hwnd` is live; `WM_APP_OPEN_URL` runs top-level after this message returns.
                // Failure is silent by design (no status pill).
                let _ = unsafe { PostMessageW(hwnd, WM_APP_OPEN_URL, 0, 0) };
            }
            0
        }
        WM_DROPFILES => {
            let hdrop = wparam as Hdrop;
            let mut pt = WinPoint::default();
            // SAFETY: `hdrop` is the valid Win32 drop handle supplied by `WM_DROPFILES`.
            unsafe { DragQueryPoint(hdrop, &mut pt) };
            // SAFETY: Query required UTF-16 buffer length for dropped file index 0.
            let len = unsafe { DragQueryFileW(hdrop, 0, ptr::null_mut(), 0) };
            if len > 0 {
                let mut buf = vec![0u16; usize::try_from(len).unwrap_or(0) + 1];
                // SAFETY: `buf` has space for `len + 1` UTF-16 code units.
                let copied = unsafe {
                    DragQueryFileW(
                        hdrop,
                        0,
                        buf.as_mut_ptr(),
                        u32::try_from(buf.len()).unwrap_or(0),
                    )
                };
                if copied > 0 {
                    let path =
                        String::from_utf16_lossy(&buf[..usize::try_from(copied).unwrap_or(0)]);
                    if state.surface.on_file_dropped(pt.x, pt.y, &path) {
                        // SAFETY: `hwnd` is valid.
                        unsafe { invalidate(hwnd) };
                    }
                }
            }
            // SAFETY: Always finish the Win32 drop handle to release shell memory.
            unsafe { DragFinish(hdrop) };
            0
        }
        // SAFETY: Forward all unhandled messages to Win32 default window procedure.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
