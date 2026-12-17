//! Raw 64-bit Win32 constants, structs, layout assertions, and FFI declarations.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

pub(super) type Hwnd = *mut c_void;
pub(super) type Hdc = *mut c_void;
pub(super) type Hinstance = *mut c_void;
pub(super) type Hdrop = *mut c_void;
pub(super) type Hcursor = *mut c_void;

pub(super) const CS_VREDRAW: u32 = 0x0001;
pub(super) const CS_HREDRAW: u32 = 0x0002;
pub(super) const CS_OWNDC: u32 = 0x0020;

pub(super) const WS_CHILD: u32 = 0x4000_0000;
pub(super) const WS_VISIBLE: u32 = 0x1000_0000;
pub(super) const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub(super) const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub(super) const WS_EX_ACCEPTFILES: u32 = 0x0000_0010;
pub(super) const ES_AUTOHSCROLL: u32 = 0x0080;

pub(super) const GWLP_WNDPROC: i32 = -4;
pub(super) const GWLP_USERDATA: i32 = -21;
pub(super) const SW_HIDE: i32 = 0;
pub(super) const SW_SHOWNORMAL: i32 = 1;
pub(super) const SW_SHOWNA: i32 = 8;
pub(super) const SWP_NOZORDER: u32 = 0x0004;
pub(super) const SWP_NOACTIVATE: u32 = 0x0010;

pub(super) const DIB_RGB_COLORS: u32 = 0;
pub(super) const SRCCOPY: u32 = 0x00CC_0020;

pub(super) const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;
pub(super) const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;

pub(super) const WM_SETFOCUS: u32 = 0x0007;
pub(super) const WM_KILLFOCUS: u32 = 0x0008;
pub(super) const WM_PAINT: u32 = 0x000F;
pub(super) const WM_ERASEBKGND: u32 = 0x0014;
pub(super) const WM_SETCURSOR: u32 = 0x0020;
pub(super) const WM_GETDLGCODE: u32 = 0x0087;
pub(super) const WM_KEYDOWN: u32 = 0x0100;
pub(super) const WM_KEYUP: u32 = 0x0101;
pub(super) const WM_CHAR: u32 = 0x0102;
pub(super) const WM_TIMER: u32 = 0x0113;
pub(super) const WM_MOUSEMOVE: u32 = 0x0200;
pub(super) const WM_LBUTTONDOWN: u32 = 0x0201;
pub(super) const WM_LBUTTONUP: u32 = 0x0202;
pub(super) const WM_CAPTURECHANGED: u32 = 0x0215;
pub(super) const WM_DROPFILES: u32 = 0x0233;
pub(super) const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP: u32 = 0x8000;
pub(super) const WM_APP_OPEN_URL: u32 = WM_APP + 1;

pub(super) const TME_LEAVE: u32 = 0x0000_0002;
pub(super) const SM_CXCURSOR: i32 = 13;
pub(super) const SM_CYCURSOR: i32 = 14;

pub(super) const VK_SHIFT: i32 = 0x10;
pub(super) const VK_CONTROL: i32 = 0x11;
pub(super) const MK_SHIFT: usize = 0x0004;
pub(super) const MK_CONTROL: usize = 0x0008;
pub(super) const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
pub(super) const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
pub(super) const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
pub(super) const TIMER_ID: usize = 1;
pub(super) const TIMER_INTERVAL_MS: u32 = 40;

pub(super) const IDC_ARROW: usize = 32512;

// UTF-16 null-terminated standard Win32 "EDIT" control class name
pub(super) const EDIT_CLASS_NAME: &[u16] = &[b'E' as u16, b'D' as u16, b'I' as u16, b'T' as u16, 0];

// UTF-16 null-terminated ShellExecuteW "open" verb
pub(super) const OPEN_VERB: &[u16] = &[b'o' as u16, b'p' as u16, b'e' as u16, b'n' as u16, 0];

// UTF-16 null-terminated window class name: "SamplerVst3ViewClass\0"
pub(super) const CLASS_NAME: &[u16] = &[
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
pub(super) struct WndClassExW {
    pub(super) cb_size: u32,
    pub(super) style: u32,
    pub(super) lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    pub(super) cb_cls_extra: i32,
    pub(super) cb_wnd_extra: i32,
    pub(super) h_instance: Hinstance,
    pub(super) h_icon: *mut c_void,
    pub(super) h_cursor: *mut c_void,
    pub(super) hbr_background: *mut c_void,
    pub(super) lpsz_menu_name: *const u16,
    pub(super) lpsz_class_name: *const u16,
    pub(super) h_icon_sm: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct WinRect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct WinPoint {
    pub(super) x: i32,
    pub(super) y: i32,
}

#[repr(C)]
pub(super) struct TrackMouseEvent {
    pub(super) cb_size: u32,
    pub(super) dw_flags: u32,
    pub(super) hwnd_track: Hwnd,
    pub(super) dw_hover_time: u32,
}

#[repr(C)]
pub(super) struct PaintStruct {
    pub(super) hdc: Hdc,
    pub(super) f_erase: i32,
    pub(super) rc_paint: WinRect,
    pub(super) f_restore: i32,
    pub(super) f_inc_update: i32,
    pub(super) rgb_reserved: [u8; 32],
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
pub(super) struct BitmapInfoHeader {
    pub(super) bi_size: u32,
    pub(super) bi_width: i32,
    pub(super) bi_height: i32,
    pub(super) bi_planes: u16,
    pub(super) bi_bit_count: u16,
    pub(super) bi_compression: u32,
    pub(super) bi_size_image: u32,
    pub(super) bi_x_pels_per_meter: i32,
    pub(super) bi_y_pels_per_meter: i32,
    pub(super) bi_clr_used: u32,
    pub(super) bi_clr_important: u32,
}

#[repr(C)]
pub(super) struct BitmapInfo {
    pub(super) bmi_header: BitmapInfoHeader,
    pub(super) bmi_colors: [u32; 1],
}

#[repr(C)]
pub(super) struct OpenFileNameW {
    pub(super) l_struct_size: u32,
    pub(super) hwnd_owner: Hwnd,
    pub(super) h_instance: Hinstance,
    pub(super) lpstr_filter: *const u16,
    pub(super) lpstr_custom_filter: *mut u16,
    pub(super) n_max_cust_filter: u32,
    pub(super) n_filter_index: u32,
    pub(super) lpstr_file: *mut u16,
    pub(super) n_max_file: u32,
    pub(super) lpstr_file_title: *mut u16,
    pub(super) n_max_file_title: u32,
    pub(super) lpstr_initial_dir: *const u16,
    pub(super) lpstr_title: *const u16,
    pub(super) flags: u32,
    pub(super) n_file_offset: u16,
    pub(super) n_file_extension: u16,
    pub(super) lpstr_def_ext: *const u16,
    pub(super) l_cust_data: isize,
    pub(super) lpfn_hook: *const c_void,
    pub(super) lp_template_name: *const u16,
    pub(super) pv_reserved: *mut c_void,
    pub(super) dw_reserved: u32,
    pub(super) flags_ex: u32,
}

const _: () = {
    assert!(size_of::<WndClassExW>() == 80);
    assert!(size_of::<PaintStruct>() == 72);
    assert!(size_of::<BitmapInfoHeader>() == 40);
    assert!(size_of::<OpenFileNameW>() == 152);
    assert!(size_of::<TrackMouseEvent>() == 24);
};

#[link(name = "user32")]
unsafe extern "system" {
    pub(super) fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    pub(super) fn CreateWindowExW(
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
    pub(super) fn DestroyWindow(hwnd: Hwnd) -> i32;
    pub(super) fn SetWindowPos(
        hwnd: Hwnd,
        hwnd_insert_after: Hwnd,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    pub(super) fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub(super) fn CallWindowProcW(
        lp_prev_wnd_func: usize,
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub(super) fn BeginPaint(hwnd: Hwnd, lp_paint: *mut PaintStruct) -> Hdc;
    pub(super) fn EndPaint(hwnd: Hwnd, lp_paint: *const PaintStruct) -> i32;
    pub(super) fn InvalidateRect(hwnd: Hwnd, lp_rect: *const WinRect, b_erase: i32) -> i32;
    pub(super) fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
    pub(super) fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
    pub(super) fn SetCapture(hwnd: Hwnd) -> Hwnd;
    pub(super) fn ReleaseCapture() -> i32;
    pub(super) fn GetFocus() -> Hwnd;
    pub(super) fn SetFocus(hwnd: Hwnd) -> Hwnd;
    pub(super) fn GetParent(hwnd: Hwnd) -> Hwnd;
    pub(super) fn IsWindow(hwnd: Hwnd) -> i32;
    pub(super) fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> i32;
    pub(super) fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, func: *const c_void) -> usize;
    pub(super) fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    pub(super) fn GetAsyncKeyState(vkey: i32) -> i16;
    pub(super) fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> Hcursor;
    pub(super) fn CreateCursor(
        h_inst: Hinstance,
        x_hot_spot: i32,
        y_hot_spot: i32,
        n_width: i32,
        n_height: i32,
        pv_and_plane: *const u8,
        pv_xor_plane: *const u8,
    ) -> Hcursor;
    pub(super) fn DestroyCursor(h_cursor: Hcursor) -> i32;
    pub(super) fn SetCursor(h_cursor: Hcursor) -> Hcursor;
    pub(super) fn GetSystemMetrics(n_index: i32) -> i32;
    pub(super) fn TrackMouseEvent(lp_event_track: *mut TrackMouseEvent) -> i32;
    pub(super) fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub(super) fn StretchDIBits(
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
    pub(super) fn DragAcceptFiles(hwnd: Hwnd, f_accept: i32);
    pub(super) fn DragQueryPoint(hdrop: Hdrop, ppt: *mut WinPoint) -> i32;
    pub(super) fn DragQueryFileW(hdrop: Hdrop, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    pub(super) fn DragFinish(hdrop: Hdrop);
    pub(super) fn ShellExecuteW(
        hwnd: Hwnd,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> Hinstance;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub(super) fn GetModuleHandleExW(
        dw_flags: u32,
        lp_module_name: *const u16,
        ph_module: *mut Hinstance,
    ) -> i32;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    pub(super) fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}
