//! Zero-dependency Win32 child window host for software-rendered plugin UIs.

#![cfg(target_os = "windows")]

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;
use std::sync::Once;

use crate::draw::Framebuffer;
use crate::ui::{SamplerUi, SharedAudioBridge};

type Hwnd = *mut c_void;
type Hdc = *mut c_void;
type Hinstance = *mut c_void;
type Hdrop = *mut c_void;

const CS_VREDRAW: u32 = 0x0001;
const CS_HREDRAW: u32 = 0x0002;
const CS_OWNDC: u32 = 0x0020;

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_EX_ACCEPTFILES: u32 = 0x0000_0010;

const GWLP_USERDATA: i32 = -21;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;

const DIB_RGB_COLORS: u32 = 0;
const SRCCOPY: u32 = 0x00CC_0020;

const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;

const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_DROPFILES: u32 = 0x0233;

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const MK_SHIFT: usize = 0x0004;
const MK_CONTROL: usize = 0x0008;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 40;

const IDC_ARROW: usize = 32512;

// UTF-16 null-terminated window class name: "SamplerVst3ViewClass\0"
const CLASS_NAME: &[u16] = &[
    b'S' as u16,
    b'a' as u16,
    b'm' as u16,
    b'p' as u16,
    b'l' as u16,
    b'e' as u16,
    b'r' as u16,
    b'V' as u16,
    b's' as u16,
    b't' as u16,
    b'3' as u16,
    b'V' as u16,
    b'i' as u16,
    b'e' as u16,
    b'w' as u16,
    b'C' as u16,
    b'l' as u16,
    b'a' as u16,
    b's' as u16,
    b's' as u16,
    0,
];

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Hinstance,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct WinPoint {
    x: i32,
    y: i32,
}

#[repr(C)]
struct PaintStruct {
    hdc: Hdc,
    f_erase: i32,
    rc_paint: WinRect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

impl Default for PaintStruct {
    fn default() -> Self {
        Self {
            hdc: ptr::null_mut(),
            f_erase: 0,
            rc_paint: WinRect::default(),
            f_restore: 0,
            f_inc_update: 0,
            rgb_reserved: [0; 32],
        }
    }
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    bmi_header: BitmapInfoHeader,
    bmi_colors: [u32; 1],
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: Hwnd,
    h_instance: Hinstance,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: *const c_void,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

const _: () = {
    assert!(size_of::<WndClassExW>() == 80);
    assert!(size_of::<PaintStruct>() == 72);
    assert!(size_of::<BitmapInfoHeader>() == 40);
    assert!(size_of::<OpenFileNameW>() == 152);
};

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: Hwnd,
        h_menu: *mut c_void,
        h_instance: Hinstance,
        lp_param: *mut c_void,
    ) -> Hwnd;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn SetWindowPos(
        hwnd: Hwnd,
        hwnd_insert_after: Hwnd,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn BeginPaint(hwnd: Hwnd, lp_paint: *mut PaintStruct) -> Hdc;
    fn EndPaint(hwnd: Hwnd, lp_paint: *const PaintStruct) -> i32;
    fn InvalidateRect(hwnd: Hwnd, lp_rect: *const WinRect, b_erase: i32) -> i32;
    fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
    fn SetCapture(hwnd: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, func: *const c_void) -> usize;
    fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    fn GetAsyncKeyState(vkey: i32) -> i16;
    fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> *mut c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn StretchDIBits(
        hdc: Hdc,
        x_dest: i32,
        y_dest: i32,
        dest_width: i32,
        dest_height: i32,
        x_src: i32,
        y_src: i32,
        src_width: i32,
        src_height: i32,
        lp_bits: *const c_void,
        lpbmi: *const BitmapInfo,
        i_usage: u32,
        rop: u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(hwnd: Hwnd, f_accept: i32);
    fn DragQueryPoint(hdrop: Hdrop, ppt: *mut WinPoint) -> i32;
    fn DragQueryFileW(hdrop: Hdrop, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    fn DragFinish(hdrop: Hdrop);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleExW(
        dw_flags: u32,
        lp_module_name: *const u16,
        ph_module: *mut Hinstance,
    ) -> i32;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

struct WindowState {
    ui: SamplerUi,
    fb: Framebuffer,
    dirty: bool,
}

pub(crate) struct NativeWindow {
    hwnd: Hwnd,
    state_ptr: *mut WindowState,
}

// SAFETY: `NativeWindow` is only accessed on the DAW UI thread per VST3 IPlugView contract.
unsafe impl Send for NativeWindow {}

impl NativeWindow {
    pub(crate) fn create(
        parent: *mut c_void,
        width: i32,
        height: i32,
        bridge: Arc<SharedAudioBridge>,
    ) -> Option<Self> {
        let h_instance = dll_hinstance();
        register_window_class(h_instance);

        let w_usize = usize::try_from(width.max(1)).unwrap_or(1);
        let h_usize = usize::try_from(height.max(1)).unwrap_or(1);

        let mut ui = SamplerUi::new(bridge);
        ui.resize(width, height);
        let mut fb = Framebuffer::new(w_usize, h_usize);
        ui.render(&mut fb);

        let state_ptr = Box::into_raw(Box::new(WindowState {
            ui,
            fb,
            dirty: false,
        }));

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
            // SAFETY: Window creation failed, so `state_ptr` is uniquely owned here.
            unsafe { drop(Box::from_raw(state_ptr)) };
            return None;
        }

        // SAFETY: `hwnd` is our newly created child window and `state_ptr` lives until `destroy`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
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
        state.ui.resize(w, h);
        state.fb.resize(
            usize::try_from(w).unwrap_or(1),
            usize::try_from(h).unwrap_or(1),
        );
        state.dirty = true;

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

    pub(crate) fn destroy(&mut self) {
        if !self.hwnd.is_null() {
            // SAFETY: Detach `GWLP_USERDATA` before destroying `hwnd` so `wnd_proc` cannot
            // access `state_ptr` during `WM_DESTROY` / `WM_NCDESTROY`.
            unsafe {
                KillTimer(self.hwnd, TIMER_ID);
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
            self.hwnd = ptr::null_mut();
        }
        if !self.state_ptr.is_null() {
            // SAFETY: `hwnd` is destroyed and `GWLP_USERDATA` is cleared, so `state_ptr` is unique.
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

unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: `GWLP_USERDATA` holds either 0 or our live `*mut WindowState`.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if state_ptr.is_null() {
        // SAFETY: Forward messages before attachment or after detachment to Win32 default handler.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `state_ptr` is non-null and valid for the lifetime of `hwnd` on the UI thread.
    let state = unsafe { &mut *state_ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if state.dirty {
                state.ui.render(&mut state.fb);
                state.dirty = false;
            }
            let mut ps = PaintStruct::default();
            // SAFETY: `BeginPaint` / `EndPaint` pair is required by Win32 inside `WM_PAINT`.
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                let w = i32::try_from(state.fb.width()).unwrap_or(0);
                let h = i32::try_from(state.fb.height()).unwrap_or(0);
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
                    // SAFETY: `state.fb.pixels()` contains `w * h` 32-bit pixels matching `bmi`.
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
                            state.fb.pixels().as_ptr().cast::<c_void>(),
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
            if state.ui.on_timer(is_ctrl_down()) {
                state.dirty = true;
                // SAFETY: `hwnd` is valid; request repaint without background erase.
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            if state.ui.on_mouse_move(x, y, ctrl) {
                state.dirty = true;
                // SAFETY: `hwnd` is valid; request repaint.
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = decode_mouse_xy(lparam);
            let ctrl = (wparam & MK_CONTROL) != 0 || is_ctrl_down();
            let shift = (wparam & MK_SHIFT) != 0 || is_shift_down();
            let result = state.ui.on_mouse_down(x, y, ctrl, shift);
            if result.open_file_dialog {
                if let Some(path) = open_wav_file_dialog(hwnd)
                    && state.ui.load_file_into_selected_pad(&path)
                {
                    state.dirty = true;
                    // SAFETY: `hwnd` is valid; request repaint after file load.
                    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
                }
            } else {
                // SAFETY: Capture mouse input during drag/hold interactions.
                unsafe { SetCapture(hwnd) };
                if result.dirty {
                    state.dirty = true;
                    // SAFETY: `hwnd` is valid; request repaint.
                    unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
                }
            }
            0
        }
        WM_LBUTTONUP => {
            // SAFETY: Release capture acquired on `WM_LBUTTONDOWN`.
            unsafe { ReleaseCapture() };
            if state.ui.on_mouse_up() {
                state.dirty = true;
                // SAFETY: `hwnd` is valid; request repaint.
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
            }
            0
        }
        WM_CAPTURECHANGED => {
            if state.ui.on_mouse_up() {
                state.dirty = true;
                // SAFETY: `hwnd` is valid; request repaint.
                unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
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
                    if state.ui.on_file_dropped(pt.x, pt.y, &path) {
                        state.dirty = true;
                        // SAFETY: `hwnd` is valid; request repaint.
                        unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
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
