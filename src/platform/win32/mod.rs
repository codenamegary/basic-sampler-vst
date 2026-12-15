//! Zero-dependency Win32 child window host for `ViewSurface`.

mod ffi;

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::{Arc, Once};

use slint::platform::Key;

use ffi::{
    BeginPaint, BitmapInfo, BitmapInfoHeader, CLASS_NAME, CS_HREDRAW, CS_OWNDC, CS_VREDRAW,
    CreateWindowExW, DIB_RGB_COLORS, DefWindowProcW, DestroyWindow, DragAcceptFiles, DragFinish,
    DragQueryFileW, DragQueryPoint, EndPaint, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GWLP_USERDATA, GetAsyncKeyState,
    GetModuleHandleExW, GetOpenFileNameW, GetWindowLongPtrW, Hdrop, Hinstance, Hwnd, IDC_ARROW,
    InvalidateRect, KillTimer, LoadCursorW, MK_CONTROL, MK_SHIFT, OFN_FILEMUSTEXIST,
    OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OpenFileNameW, PaintStruct, RegisterClassExW,
    ReleaseCapture, SRCCOPY, SWP_NOACTIVATE, SWP_NOZORDER, SetCapture, SetFocus, SetTimer,
    SetWindowLongPtrW, SetWindowPos, StretchDIBits, TIMER_ID, TIMER_INTERVAL_MS, VK_BACK,
    VK_CONTROL, VK_DELETE, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_TAB, WM_CAPTURECHANGED, WM_CHAR, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_ACCEPTFILES, WS_VISIBLE, WinPoint, WndClassExW,
};

use crate::bridge::SharedAudioBridge;
use crate::ui::ViewSurface;

#[must_use]
pub(crate) fn is_platform_type_supported(platform_type: &[u8]) -> bool {
    platform_type == b"HWND"
}

pub(crate) struct NativeWindow {
    hwnd: Hwnd,
    surface_ptr: *mut ViewSurface,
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
        let surface_ptr = Box::into_raw(Box::new(surface));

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
            // SAFETY: Window creation failed, so `surface_ptr` is uniquely owned here.
            unsafe { drop(Box::from_raw(surface_ptr)) };
            return None;
        }

        // SAFETY: `hwnd` is our newly created child window and `surface_ptr` lives until `destroy`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, surface_ptr as isize);
            DragAcceptFiles(hwnd, 1);
            SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, ptr::null());
            InvalidateRect(hwnd, ptr::null(), 0);
        }

        Some(Self { hwnd, surface_ptr })
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        if self.hwnd.is_null() || self.surface_ptr.is_null() {
            return;
        }
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: `surface_ptr` is owned by this `NativeWindow` on the UI thread.
        let surface = unsafe { &mut *self.surface_ptr };
        surface.resize(w, h);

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

    pub(crate) fn on_key_pressed(&mut self, text: &str) -> bool {
        if self.hwnd.is_null() || self.surface_ptr.is_null() {
            return false;
        }
        // SAFETY: `surface_ptr` is owned by this `NativeWindow` on the UI thread.
        let surface = unsafe { &mut *self.surface_ptr };
        let consumed = surface.on_key_pressed(text);
        if consumed {
            // SAFETY: `self.hwnd` is live.
            unsafe { invalidate(self.hwnd) };
        }
        consumed
    }

    pub(crate) fn on_key_released(&mut self, text: &str) -> bool {
        if self.hwnd.is_null() || self.surface_ptr.is_null() {
            return false;
        }
        // SAFETY: `surface_ptr` is owned by this `NativeWindow` on the UI thread.
        let surface = unsafe { &mut *self.surface_ptr };
        let consumed = surface.on_key_released(text);
        if consumed {
            // SAFETY: `self.hwnd` is live.
            unsafe { invalidate(self.hwnd) };
        }
        consumed
    }

    pub(crate) fn on_focus_lost(&mut self) {
        if self.hwnd.is_null() || self.surface_ptr.is_null() {
            return;
        }
        // SAFETY: `surface_ptr` is owned by this `NativeWindow` on the UI thread.
        let surface = unsafe { &mut *self.surface_ptr };
        if surface.on_focus_lost() {
            // SAFETY: `self.hwnd` is live.
            unsafe { invalidate(self.hwnd) };
        }
    }

    pub(crate) fn destroy(&mut self) {
        if !self.hwnd.is_null() {
            // SAFETY: Detach `GWLP_USERDATA` before destroying `hwnd` so `wnd_proc` cannot
            // access `surface_ptr` during `WM_DESTROY` / `WM_NCDESTROY`.
            unsafe {
                KillTimer(self.hwnd, TIMER_ID);
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
            self.hwnd = ptr::null_mut();
        }
        if !self.surface_ptr.is_null() {
            // SAFETY: `hwnd` is destroyed and `GWLP_USERDATA` is cleared, so `surface_ptr` is unique.
            unsafe { drop(Box::from_raw(self.surface_ptr)) };
            self.surface_ptr = ptr::null_mut();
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

fn win32_vk_to_slint_text(vk: usize) -> Option<String> {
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

fn win32_char_to_slint_text(code: usize) -> Option<String> {
    let ch = char::from_u32(u32::try_from(code).ok()?)?;
    (!ch.is_control()).then(|| String::from(ch))
}

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: `GWLP_USERDATA` holds either 0 or our live `*mut ViewSurface`.
    let surface_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ViewSurface;
    if surface_ptr.is_null() {
        // SAFETY: Forward messages before attachment or after detachment to Win32 default handler.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `surface_ptr` is non-null and valid for the lifetime of `hwnd` on the UI thread.
    let surface = unsafe { &mut *surface_ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let (pixels, w, h) = surface.present_pixels();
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
            if surface.on_timer(is_ctrl_down()) {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            if surface.on_mouse_move(x, y, ctrl) {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            let shift = (wparam & MK_SHIFT) != 0 || is_shift_down();
            let result = surface.on_mouse_down(x, y, ctrl, shift);
            if result.open_file_dialog {
                if let Some(path) = open_wav_file_dialog(hwnd)
                    && surface.load_file_into_selected_pad(&path)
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
        WM_LBUTTONUP => {
            // SAFETY: Release capture acquired on `WM_LBUTTONDOWN`.
            unsafe { ReleaseCapture() };
            let dirty = surface.on_mouse_up();
            if surface.is_text_input_active() {
                // SAFETY: `hwnd` is valid; claim keyboard focus while inline rename is active.
                unsafe { SetFocus(hwnd) };
            }
            if dirty {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_KEYDOWN => {
            if let Some(text) = win32_vk_to_slint_text(wparam)
                && surface.on_key_pressed(&text)
            {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
                return 0;
            }
            // SAFETY: Forward unhandled keys to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KEYUP => {
            if let Some(text) = win32_vk_to_slint_text(wparam)
                && surface.on_key_released(&text)
            {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
                return 0;
            }
            // SAFETY: Forward unhandled keys to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            if let Some(text) = win32_char_to_slint_text(wparam)
                && surface.on_key_pressed(&text)
            {
                let _ = surface.on_key_released(&text);
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
                return 0;
            }
            // SAFETY: Forward unhandled chars to Win32 default handler.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_KILLFOCUS => {
            if surface.on_focus_lost() {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
            }
            0
        }
        WM_CAPTURECHANGED => {
            if surface.on_mouse_up() {
                // SAFETY: `hwnd` is valid.
                unsafe { invalidate(hwnd) };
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
                    if surface.on_file_dropped(pt.x, pt.y, &path) {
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
