//! Raw 64-bit Xlib constants, structs, layout assertions, and dynamic `libX11` loader.

use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::mem::{offset_of, size_of};
use std::ptr;
use std::sync::OnceLock;

pub(super) type Xid = c_ulong;
pub(super) type Window = Xid;
pub(super) type Drawable = Xid;
pub(super) type Pixmap = Xid;
pub(super) type Colormap = Xid;
pub(super) type Cursor = Xid;
pub(super) type Atom = c_ulong;
pub(super) type Time = c_ulong;
pub(super) type VisualId = c_ulong;
pub(super) type KeySym = c_ulong;
pub(super) type Gc = *mut c_void;

#[repr(C)]
pub(super) struct Display {
    _opaque: [u8; 0],
}

#[repr(C)]
pub(super) struct Screen {
    _opaque: [u8; 0],
}

// Event types
pub(super) const KEY_PRESS: c_int = 2;
pub(super) const KEY_RELEASE: c_int = 3;
pub(super) const BUTTON_PRESS: c_int = 4;
pub(super) const BUTTON_RELEASE: c_int = 5;
pub(super) const MOTION_NOTIFY: c_int = 6;
pub(super) const ENTER_NOTIFY: c_int = 7;
pub(super) const LEAVE_NOTIFY: c_int = 8;
pub(super) const FOCUS_OUT: c_int = 10;
pub(super) const EXPOSE: c_int = 12;
pub(super) const CONFIGURE_NOTIFY: c_int = 22;
pub(super) const SELECTION_NOTIFY: c_int = 31;
pub(super) const CLIENT_MESSAGE: c_int = 33;

// Event masks
pub(super) const NO_EVENT_MASK: c_long = 0;
pub(super) const KEY_PRESS_MASK: c_long = 1 << 0;
pub(super) const KEY_RELEASE_MASK: c_long = 1 << 1;
pub(super) const BUTTON_PRESS_MASK: c_long = 1 << 2;
pub(super) const BUTTON_RELEASE_MASK: c_long = 1 << 3;
pub(super) const ENTER_WINDOW_MASK: c_long = 1 << 4;
pub(super) const LEAVE_WINDOW_MASK: c_long = 1 << 5;
pub(super) const POINTER_MOTION_MASK: c_long = 1 << 6;
pub(super) const EXPOSURE_MASK: c_long = 1 << 15;
pub(super) const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
pub(super) const FOCUS_CHANGE_MASK: c_long = 1 << 21;
pub(super) const REVERT_TO_PARENT: c_int = 2;

// CreateWindow attribute value masks
pub(super) const CW_BACK_PIXMAP: c_ulong = 1 << 0;
pub(super) const CW_BORDER_PIXEL: c_ulong = 1 << 3;
pub(super) const CW_EVENT_MASK: c_ulong = 1 << 11;
pub(super) const CW_COLORMAP: c_ulong = 1 << 13;

// Input / modifier / image / property constants
pub(super) const SHIFT_MASK: c_uint = 1 << 0;
pub(super) const CONTROL_MASK: c_uint = 1 << 2;
pub(super) const BUTTON1: c_uint = 1;
pub(super) const INPUT_OUTPUT: c_uint = 1;
pub(super) const Z_PIXMAP: c_int = 2;
pub(super) const LSB_FIRST: c_int = 0;
pub(super) const PROP_MODE_REPLACE: c_int = 0;
pub(super) const ANY_PROPERTY_TYPE: Atom = 0;
pub(super) const CURRENT_TIME: Time = 0;
pub(super) const XA_ATOM: Atom = 4;
pub(super) const TIMER_INTERVAL_MS: u64 = 40;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

#[repr(C)]
pub(super) struct Visual {
    pub(super) ext_data: *mut c_void,
    pub(super) visualid: VisualId,
    pub(super) class: c_int,
    pub(super) red_mask: c_ulong,
    pub(super) green_mask: c_ulong,
    pub(super) blue_mask: c_ulong,
    pub(super) bits_per_rgb: c_int,
    pub(super) map_entries: c_int,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct XSetWindowAttributes {
    pub(super) background_pixmap: Pixmap,
    pub(super) background_pixel: c_ulong,
    pub(super) border_pixmap: Pixmap,
    pub(super) border_pixel: c_ulong,
    pub(super) bit_gravity: c_int,
    pub(super) win_gravity: c_int,
    pub(super) backing_store: c_int,
    pub(super) backing_planes: c_ulong,
    pub(super) backing_pixel: c_ulong,
    pub(super) save_under: c_int,
    pub(super) event_mask: c_long,
    pub(super) do_not_propagate_mask: c_long,
    pub(super) override_redirect: c_int,
    pub(super) colormap: Colormap,
    pub(super) cursor: Cursor,
}

#[repr(C)]
pub(super) struct XWindowAttributes {
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) width: c_int,
    pub(super) height: c_int,
    pub(super) border_width: c_int,
    pub(super) depth: c_int,
    pub(super) visual: *mut Visual,
    pub(super) root: Window,
    pub(super) class: c_int,
    pub(super) bit_gravity: c_int,
    pub(super) win_gravity: c_int,
    pub(super) backing_store: c_int,
    pub(super) backing_planes: c_ulong,
    pub(super) backing_pixel: c_ulong,
    pub(super) save_under: c_int,
    pub(super) colormap: Colormap,
    pub(super) map_installed: c_int,
    pub(super) map_state: c_int,
    pub(super) all_event_masks: c_long,
    pub(super) your_event_mask: c_long,
    pub(super) do_not_propagate_mask: c_long,
    pub(super) override_redirect: c_int,
    pub(super) screen: *mut Screen,
}

impl Default for XWindowAttributes {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            border_width: 0,
            depth: 0,
            visual: ptr::null_mut(),
            root: 0,
            class: 0,
            bit_gravity: 0,
            win_gravity: 0,
            backing_store: 0,
            backing_planes: 0,
            backing_pixel: 0,
            save_under: 0,
            colormap: 0,
            map_installed: 0,
            map_state: 0,
            all_event_masks: 0,
            your_event_mask: 0,
            do_not_propagate_mask: 0,
            override_redirect: 0,
            screen: ptr::null_mut(),
        }
    }
}

#[repr(C)]
pub(super) struct XImageFuncs {
    pub(super) create_image: *mut c_void,
    pub(super) destroy_image: *mut c_void,
    pub(super) get_pixel: *mut c_void,
    pub(super) put_pixel: *mut c_void,
    pub(super) sub_image: *mut c_void,
    pub(super) add_pixel: *mut c_void,
}

#[repr(C)]
pub(super) struct XImage {
    pub(super) width: c_int,
    pub(super) height: c_int,
    pub(super) xoffset: c_int,
    pub(super) format: c_int,
    pub(super) data: *mut c_char,
    pub(super) byte_order: c_int,
    pub(super) bitmap_unit: c_int,
    pub(super) bitmap_bit_order: c_int,
    pub(super) bitmap_pad: c_int,
    pub(super) depth: c_int,
    pub(super) bytes_per_line: c_int,
    pub(super) bits_per_pixel: c_int,
    pub(super) red_mask: c_ulong,
    pub(super) green_mask: c_ulong,
    pub(super) blue_mask: c_ulong,
    pub(super) obdata: *mut c_char,
    pub(super) f: XImageFuncs,
}

impl Default for XImage {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            xoffset: 0,
            format: Z_PIXMAP,
            data: ptr::null_mut(),
            byte_order: LSB_FIRST,
            bitmap_unit: 32,
            bitmap_bit_order: LSB_FIRST,
            bitmap_pad: 32,
            depth: 24,
            bytes_per_line: 0,
            bits_per_pixel: 32,
            red_mask: 0,
            green_mask: 0,
            blue_mask: 0,
            obdata: ptr::null_mut(),
            f: XImageFuncs {
                create_image: ptr::null_mut(),
                destroy_image: ptr::null_mut(),
                get_pixel: ptr::null_mut(),
                put_pixel: ptr::null_mut(),
                sub_image: ptr::null_mut(),
                add_pixel: ptr::null_mut(),
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XExposeEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) width: c_int,
    pub(super) height: c_int,
    pub(super) count: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XButtonEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) root: Window,
    pub(super) subwindow: Window,
    pub(super) time: Time,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) x_root: c_int,
    pub(super) y_root: c_int,
    pub(super) state: c_uint,
    pub(super) button: c_uint,
    pub(super) same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XMotionEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) root: Window,
    pub(super) subwindow: Window,
    pub(super) time: Time,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) x_root: c_int,
    pub(super) y_root: c_int,
    pub(super) state: c_uint,
    pub(super) is_hint: c_char,
    pub(super) same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XKeyEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) root: Window,
    pub(super) subwindow: Window,
    pub(super) time: Time,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) x_root: c_int,
    pub(super) y_root: c_int,
    pub(super) state: c_uint,
    pub(super) keycode: c_uint,
    pub(super) same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XCrossingEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) root: Window,
    pub(super) subwindow: Window,
    pub(super) time: Time,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) x_root: c_int,
    pub(super) y_root: c_int,
    pub(super) mode: c_int,
    pub(super) detail: c_int,
    pub(super) same_screen: c_int,
    pub(super) focus: c_int,
    pub(super) state: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XConfigureEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) event: Window,
    pub(super) window: Window,
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) width: c_int,
    pub(super) height: c_int,
    pub(super) border_width: c_int,
    pub(super) above: Window,
    pub(super) override_redirect: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) union XClientMessageData {
    pub(super) b: [c_char; 20],
    pub(super) s: [i16; 10],
    pub(super) l: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XClientMessageEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) window: Window,
    pub(super) message_type: Atom,
    pub(super) format: c_int,
    pub(super) data: XClientMessageData,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct XSelectionEvent {
    pub(super) kind: c_int,
    pub(super) serial: c_ulong,
    pub(super) send_event: c_int,
    pub(super) display: *mut Display,
    pub(super) requestor: Window,
    pub(super) selection: Atom,
    pub(super) target: Atom,
    pub(super) property: Atom,
    pub(super) time: Time,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) union XEvent {
    pub(super) kind: c_int,
    pub(super) expose: XExposeEvent,
    pub(super) button: XButtonEvent,
    pub(super) motion: XMotionEvent,
    pub(super) key: XKeyEvent,
    pub(super) crossing: XCrossingEvent,
    pub(super) configure: XConfigureEvent,
    pub(super) client: XClientMessageEvent,
    pub(super) selection: XSelectionEvent,
    pub(super) pad: [c_long; 24],
}

impl Default for XEvent {
    fn default() -> Self {
        Self { pad: [0; 24] }
    }
}

// Compile-time ABI guards verified against <X11/Xlib.h> on 64-bit Linux.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Window>() == 8);
    assert!(size_of::<Atom>() == 8);
    assert!(size_of::<Visual>() == 56);
    assert!(offset_of!(Visual, red_mask) == 24);
    assert!(offset_of!(Visual, green_mask) == 32);
    assert!(offset_of!(Visual, blue_mask) == 40);
    assert!(size_of::<XSetWindowAttributes>() == 112);
    assert!(offset_of!(XSetWindowAttributes, background_pixmap) == 0);
    assert!(offset_of!(XSetWindowAttributes, border_pixel) == 24);
    assert!(offset_of!(XSetWindowAttributes, event_mask) == 72);
    assert!(offset_of!(XSetWindowAttributes, colormap) == 96);
    assert!(size_of::<XWindowAttributes>() == 136);
    assert!(offset_of!(XWindowAttributes, width) == 8);
    assert!(offset_of!(XWindowAttributes, height) == 12);
    assert!(offset_of!(XWindowAttributes, depth) == 20);
    assert!(offset_of!(XWindowAttributes, visual) == 24);
    assert!(offset_of!(XWindowAttributes, root) == 32);
    assert!(offset_of!(XWindowAttributes, colormap) == 80);
    assert!(offset_of!(XWindowAttributes, screen) == 128);
    assert!(size_of::<XImage>() == 136);
    assert!(offset_of!(XImage, data) == 16);
    assert!(offset_of!(XImage, depth) == 40);
    assert!(offset_of!(XImage, bytes_per_line) == 44);
    assert!(offset_of!(XImage, bits_per_pixel) == 48);
    assert!(offset_of!(XImage, red_mask) == 56);
    assert!(offset_of!(XImage, f) == 88);
    assert!(size_of::<XEvent>() == 192);
    assert!(size_of::<XExposeEvent>() == 64);
    assert!(offset_of!(XExposeEvent, count) == 56);
    assert!(size_of::<XButtonEvent>() == 96);
    assert!(offset_of!(XButtonEvent, x) == 64);
    assert!(offset_of!(XButtonEvent, y) == 68);
    assert!(offset_of!(XButtonEvent, state) == 80);
    assert!(offset_of!(XButtonEvent, button) == 84);
    assert!(size_of::<XMotionEvent>() == 96);
    assert!(offset_of!(XMotionEvent, state) == 80);
    assert!(size_of::<XKeyEvent>() == 96);
    assert!(offset_of!(XKeyEvent, state) == 80);
    assert!(size_of::<XCrossingEvent>() == 104);
    assert!(offset_of!(XCrossingEvent, state) == 96);
    assert!(size_of::<XConfigureEvent>() == 88);
    assert!(offset_of!(XConfigureEvent, width) == 56);
    assert!(offset_of!(XConfigureEvent, height) == 60);
    assert!(size_of::<XClientMessageEvent>() == 96);
    assert!(offset_of!(XClientMessageEvent, message_type) == 40);
    assert!(offset_of!(XClientMessageEvent, format) == 48);
    assert!(offset_of!(XClientMessageEvent, data) == 56);
    assert!(size_of::<XSelectionEvent>() == 72);
    assert!(offset_of!(XSelectionEvent, selection) == 40);
    assert!(offset_of!(XSelectionEvent, property) == 56);
};

/// Function table dynamically loaded from `libX11.so.6` via `dlopen`.
///
/// Loading `libX11` at runtime keeps the plugin build free of `libx11-dev` and lets
/// headless DAW plugin scanners load audio DSP even when X11 is absent.
pub(super) struct X11Lib {
    pub(super) open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
    pub(super) close_display: unsafe extern "C" fn(*mut Display) -> c_int,
    pub(super) connection_number: unsafe extern "C" fn(*mut Display) -> c_int,
    pub(super) default_screen: unsafe extern "C" fn(*mut Display) -> c_int,
    pub(super) default_depth: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
    pub(super) default_visual: unsafe extern "C" fn(*mut Display, c_int) -> *mut Visual,
    pub(super) default_colormap: unsafe extern "C" fn(*mut Display, c_int) -> Colormap,
    pub(super) get_window_attributes:
        unsafe extern "C" fn(*mut Display, Window, *mut XWindowAttributes) -> c_int,
    pub(super) create_window: unsafe extern "C" fn(
        *mut Display,
        Window,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_uint,
        c_int,
        c_uint,
        *mut Visual,
        c_ulong,
        *mut XSetWindowAttributes,
    ) -> Window,
    pub(super) destroy_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    pub(super) map_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    pub(super) resize_window: unsafe extern "C" fn(*mut Display, Window, c_uint, c_uint) -> c_int,
    pub(super) create_gc: unsafe extern "C" fn(*mut Display, Drawable, c_ulong, *mut c_void) -> Gc,
    pub(super) free_gc: unsafe extern "C" fn(*mut Display, Gc) -> c_int,
    pub(super) init_image: unsafe extern "C" fn(*mut XImage) -> c_int,
    pub(super) put_image: unsafe extern "C" fn(
        *mut Display,
        Drawable,
        Gc,
        *mut XImage,
        c_int,
        c_int,
        c_int,
        c_int,
        c_uint,
        c_uint,
    ) -> c_int,
    pub(super) flush: unsafe extern "C" fn(*mut Display) -> c_int,
    pub(super) pending: unsafe extern "C" fn(*mut Display) -> c_int,
    pub(super) next_event: unsafe extern "C" fn(*mut Display, *mut XEvent) -> c_int,
    pub(super) query_pointer: unsafe extern "C" fn(
        *mut Display,
        Window,
        *mut Window,
        *mut Window,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int,
    pub(super) translate_coordinates: unsafe extern "C" fn(
        *mut Display,
        Window,
        Window,
        c_int,
        c_int,
        *mut c_int,
        *mut c_int,
        *mut Window,
    ) -> c_int,
    pub(super) intern_atom: unsafe extern "C" fn(*mut Display, *const c_char, c_int) -> Atom,
    pub(super) change_property: unsafe extern "C" fn(
        *mut Display,
        Window,
        Atom,
        Atom,
        c_int,
        c_int,
        *const u8,
        c_int,
    ) -> c_int,
    pub(super) get_window_property: unsafe extern "C" fn(
        *mut Display,
        Window,
        Atom,
        c_long,
        c_long,
        c_int,
        Atom,
        *mut Atom,
        *mut c_int,
        *mut c_ulong,
        *mut c_ulong,
        *mut *mut u8,
    ) -> c_int,
    pub(super) convert_selection:
        unsafe extern "C" fn(*mut Display, Atom, Atom, Atom, Window, Time) -> c_int,
    pub(super) send_event:
        unsafe extern "C" fn(*mut Display, Window, c_int, c_long, *mut XEvent) -> c_int,
    pub(super) lookup_string:
        unsafe extern "C" fn(*mut XKeyEvent, *mut c_char, c_int, *mut KeySym, *mut c_void) -> c_int,
    pub(super) set_input_focus: unsafe extern "C" fn(*mut Display, Window, c_int, Time) -> c_int,
    pub(super) create_font_cursor: unsafe extern "C" fn(*mut Display, c_uint) -> Cursor,
    pub(super) define_cursor: unsafe extern "C" fn(*mut Display, Window, Cursor) -> c_int,
    pub(super) undefine_cursor: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    pub(super) free_cursor: unsafe extern "C" fn(*mut Display, Cursor) -> c_int,
    pub(super) xcursor_library_load_cursor:
        Option<unsafe extern "C" fn(*mut Display, *const c_char) -> Cursor>,
    pub(super) free: unsafe extern "C" fn(*mut c_void) -> c_int,
}

// SAFETY: `X11Lib` only stores immutable function pointers loaded from `libX11.so.6`.
unsafe impl Send for X11Lib {}
// SAFETY: `X11Lib` only stores immutable function pointers loaded from `libX11.so.6`.
unsafe impl Sync for X11Lib {}

unsafe fn load_sym<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: Caller passes a valid `dlopen` handle and a null-terminated symbol name.
    let sym = unsafe { dlsym(handle, name.as_ptr()) };
    if sym.is_null() {
        return None;
    }
    // SAFETY: `T` is a C function pointer matching the Xlib symbol requested by `name`.
    Some(unsafe { std::mem::transmute_copy(&sym) })
}

impl X11Lib {
    pub(super) fn get() -> Option<&'static Self> {
        static LIB: OnceLock<Option<X11Lib>> = OnceLock::new();
        LIB.get_or_init(Self::load).as_ref()
    }

    fn load() -> Option<Self> {
        let handle = open_libx11();
        if handle.is_null() {
            return None;
        }

        // SAFETY: `handle` is non-null and every symbol name matches its Xlib C signature.
        let loaded = unsafe {
            (|| {
                Some(Self {
                    open_display: load_sym(handle, c"XOpenDisplay")?,
                    close_display: load_sym(handle, c"XCloseDisplay")?,
                    connection_number: load_sym(handle, c"XConnectionNumber")?,
                    default_screen: load_sym(handle, c"XDefaultScreen")?,
                    default_depth: load_sym(handle, c"XDefaultDepth")?,
                    default_visual: load_sym(handle, c"XDefaultVisual")?,
                    default_colormap: load_sym(handle, c"XDefaultColormap")?,
                    get_window_attributes: load_sym(handle, c"XGetWindowAttributes")?,
                    create_window: load_sym(handle, c"XCreateWindow")?,
                    destroy_window: load_sym(handle, c"XDestroyWindow")?,
                    map_window: load_sym(handle, c"XMapWindow")?,
                    resize_window: load_sym(handle, c"XResizeWindow")?,
                    create_gc: load_sym(handle, c"XCreateGC")?,
                    free_gc: load_sym(handle, c"XFreeGC")?,
                    init_image: load_sym(handle, c"XInitImage")?,
                    put_image: load_sym(handle, c"XPutImage")?,
                    flush: load_sym(handle, c"XFlush")?,
                    pending: load_sym(handle, c"XPending")?,
                    next_event: load_sym(handle, c"XNextEvent")?,
                    query_pointer: load_sym(handle, c"XQueryPointer")?,
                    translate_coordinates: load_sym(handle, c"XTranslateCoordinates")?,
                    intern_atom: load_sym(handle, c"XInternAtom")?,
                    change_property: load_sym(handle, c"XChangeProperty")?,
                    get_window_property: load_sym(handle, c"XGetWindowProperty")?,
                    convert_selection: load_sym(handle, c"XConvertSelection")?,
                    send_event: load_sym(handle, c"XSendEvent")?,
                    lookup_string: load_sym(handle, c"XLookupString")?,
                    set_input_focus: load_sym(handle, c"XSetInputFocus")?,
                    create_font_cursor: load_sym(handle, c"XCreateFontCursor")?,
                    define_cursor: load_sym(handle, c"XDefineCursor")?,
                    undefine_cursor: load_sym(handle, c"XUndefineCursor")?,
                    free_cursor: load_sym(handle, c"XFreeCursor")?,
                    xcursor_library_load_cursor: load_xcursor_symbol(),
                    free: load_sym(handle, c"XFree")?,
                })
            })()
        };

        if loaded.is_none() {
            // SAFETY: Close `handle` only if symbol resolution failed; otherwise keep it resident.
            unsafe {
                dlclose(handle);
            }
        }
        loaded
    }

    #[cfg(test)]
    pub(super) fn library_present() -> bool {
        let handle = open_libx11();
        if handle.is_null() {
            false
        } else {
            // SAFETY: Immediately release the probe handle returned by `open_libx11`.
            unsafe { dlclose(handle) };
            true
        }
    }
}

fn open_libx11() -> *mut c_void {
    let flags = RTLD_LAZY | RTLD_LOCAL;
    // SAFETY: Passing static null-terminated library names to `dlopen`.
    let handle = unsafe { dlopen(c"libX11.so.6".as_ptr(), flags) };
    if !handle.is_null() {
        return handle;
    }
    // SAFETY: Fallback to unversioned soname if `libX11.so.6` is unavailable.
    unsafe { dlopen(c"libX11.so".as_ptr(), flags) }
}

fn load_xcursor_symbol() -> Option<unsafe extern "C" fn(*mut Display, *const c_char) -> Cursor> {
    let flags = RTLD_LAZY | RTLD_LOCAL;
    // SAFETY: Passing static null-terminated library names to `dlopen`.
    let mut handle = unsafe { dlopen(c"libXcursor.so.1".as_ptr(), flags) };
    if handle.is_null() {
        // SAFETY: Fallback to unversioned soname if `libXcursor.so.1` is unavailable.
        handle = unsafe { dlopen(c"libXcursor.so".as_ptr(), flags) };
    }
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` is non-null and `XcursorLibraryLoadCursor` matches the C signature.
    let sym = unsafe { load_sym(handle, c"XcursorLibraryLoadCursor") };
    if sym.is_none() {
        // SAFETY: Release `handle` if the symbol was missing; otherwise keep it resident.
        unsafe { dlclose(handle) };
    }
    sym
}

#[cfg(test)]
pub(super) unsafe fn default_root_window(display: *mut Display, screen: c_int) -> Window {
    // SAFETY: Resolve `XRootWindow` from already-loaded `libX11` for test host windows.
    unsafe {
        let handle = open_libx11();
        assert!(!handle.is_null());
        let sym: unsafe extern "C" fn(*mut Display, c_int) -> Window =
            load_sym(handle, c"XRootWindow").expect("XRootWindow symbol");
        let root = sym(display, screen);
        dlclose(handle);
        root
    }
}

#[cfg(test)]
pub(super) unsafe fn sync_display(display: *mut Display) {
    // SAFETY: Resolve `XSync` from already-loaded `libX11` so any X11 errors surface in tests.
    unsafe {
        let handle = open_libx11();
        assert!(!handle.is_null());
        let sym: unsafe extern "C" fn(*mut Display, c_int) -> c_int =
            load_sym(handle, c"XSync").expect("XSync symbol");
        sym(display, 0);
        dlclose(handle);
    }
}
