//! Zero-dependency X11 child window host (`X11EmbedWindowID` + VST3 `IRunLoop`) for `ViewSurface`.

mod ffi;
mod protocol;
mod runloop;

use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::io::ErrorKind;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::Arc;

use ffi::{
    ANY_PROPERTY_TYPE, Atom, BUTTON_PRESS, BUTTON_PRESS_MASK, BUTTON_RELEASE, BUTTON_RELEASE_MASK,
    BUTTON1, CLIENT_MESSAGE, CONFIGURE_NOTIFY, CONTROL_MASK, CURRENT_TIME, CW_BACK_PIXMAP,
    CW_BORDER_PIXEL, CW_COLORMAP, CW_EVENT_MASK, Cursor, Display, ENTER_NOTIFY, ENTER_WINDOW_MASK,
    EXPOSE, EXPOSURE_MASK, FOCUS_CHANGE_MASK, FOCUS_OUT, Gc, INPUT_OUTPUT, KEY_PRESS,
    KEY_PRESS_MASK, KEY_RELEASE, KEY_RELEASE_MASK, KeySym, LEAVE_NOTIFY, LEAVE_WINDOW_MASK,
    LSB_FIRST, MOTION_NOTIFY, NO_EVENT_MASK, POINTER_MOTION_MASK, PROP_MODE_REPLACE,
    REVERT_TO_PARENT, SELECTION_NOTIFY, SHIFT_MASK, STRUCTURE_NOTIFY_MASK, TIMER_INTERVAL_MS, Time,
    Window, X11Lib, XA_ATOM, XClientMessageData, XClientMessageEvent, XEvent, XImage,
    XSelectionEvent, XSetWindowAttributes, XWindowAttributes, Z_PIXMAP,
};
use protocol::{
    decode_xdnd_root_xy, open_url_with, pack_pixels_for_x11, parse_file_dialog_output,
    parse_xdnd_uri_list, x11_cursor_names, x11_font_cursor_shape, x11_key_to_slint_text,
};
use runloop::RunLoopRegistration;

use crate::bridge::SharedAudioBridge;
use crate::ui::{UiCursor, ViewSurface};

#[must_use]
pub(crate) fn is_platform_type_supported(platform_type: &[u8]) -> bool {
    platform_type == b"X11EmbedWindowID"
}

/// Opens `url` in the default browser on the UI thread, ignoring failures silently.
pub(crate) fn open_url(url: &str) {
    open_url_with(url, |bin, args| {
        Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    });
}

struct XdndAtoms {
    aware: Atom,
    enter: Atom,
    position: Atom,
    status: Atom,
    drop_msg: Atom,
    finished: Atom,
    selection: Atom,
    type_list: Atom,
    action_copy: Atom,
    uri_list: Atom,
    drop_property: Atom,
}

impl XdndAtoms {
    /// # Safety
    /// `display` must be a live X11 `Display` opened via `x11.open_display`.
    unsafe fn intern_all(x11: &X11Lib, display: *mut Display) -> Self {
        let intern = |name: &CStr| -> Atom {
            // SAFETY: `display` is live and `name` is a static null-terminated ASCII string.
            unsafe { (x11.intern_atom)(display, name.as_ptr(), 0) }
        };
        Self {
            aware: intern(c"XdndAware"),
            enter: intern(c"XdndEnter"),
            position: intern(c"XdndPosition"),
            status: intern(c"XdndStatus"),
            drop_msg: intern(c"XdndDrop"),
            finished: intern(c"XdndFinished"),
            selection: intern(c"XdndSelection"),
            type_list: intern(c"XdndTypeList"),
            action_copy: intern(c"XdndActionCopy"),
            uri_list: intern(c"text/uri-list"),
            drop_property: intern(c"SAMPLER_XDND_DATA"),
        }
    }
}

struct X11State {
    x11: &'static X11Lib,
    display: *mut Display,
    root: Window,
    window: Window,
    gc: Gc,
    depth: i32,
    red_mask: u64,
    green_mask: u64,
    blue_mask: u64,
    surface: ViewSurface,
    pixel_scratch: Vec<u32>,
    ctrl_down: bool,
    active_cursor: UiCursor,
    cursors: [Cursor; UiCursor::COUNT],
    atoms: XdndAtoms,
    xdnd_source: Window,
    xdnd_drop_x: i32,
    xdnd_drop_y: i32,
    xdnd_accepts: bool,
}

impl X11State {
    fn paint(&mut self) {
        let (pixels, w, h) = self.surface.present_pixels();
        if w <= 0 || h <= 0 {
            return;
        }

        let standard_24 = self.depth == 24
            && self.red_mask == 0x00FF_0000
            && self.green_mask == 0x0000_FF00
            && self.blue_mask == 0x0000_00FF;

        let data_ptr: *const u32 = if standard_24 {
            pixels.as_ptr()
        } else {
            pack_pixels_for_x11(
                pixels,
                self.depth,
                self.red_mask,
                self.green_mask,
                self.blue_mask,
                &mut self.pixel_scratch,
            );
            self.pixel_scratch.as_ptr()
        };

        let mut img = XImage {
            width: w,
            height: h,
            xoffset: 0,
            format: Z_PIXMAP,
            // Xlib takes `*mut c_char`, but `XPutImage` only reads from `data`.
            data: data_ptr.cast_mut().cast::<c_char>(),
            byte_order: LSB_FIRST,
            bitmap_unit: 32,
            bitmap_bit_order: LSB_FIRST,
            bitmap_pad: 32,
            depth: self.depth,
            bytes_per_line: w.saturating_mul(4),
            bits_per_pixel: 32,
            red_mask: self.red_mask as c_ulong,
            green_mask: self.green_mask as c_ulong,
            blue_mask: self.blue_mask as c_ulong,
            ..XImage::default()
        };

        // SAFETY: `img` points to `w * h` initialized 32-bit pixels matching `self.depth`
        // and the visual masks; `self.display`, `self.window`, and `self.gc` are live.
        unsafe {
            if (self.x11.init_image)(&mut img) != 0 {
                let uw = u32::try_from(w).unwrap_or(1);
                let uh = u32::try_from(h).unwrap_or(1);
                (self.x11.put_image)(
                    self.display,
                    self.window,
                    self.gc,
                    &mut img,
                    0,
                    0,
                    0,
                    0,
                    uw,
                    uh,
                );
                (self.x11.flush)(self.display);
            }
        }
    }

    fn sync_cursor(&mut self) {
        let next = self.surface.cursor();
        if next == self.active_cursor {
            return;
        }
        self.active_cursor = next;
        if next == UiCursor::Default {
            // SAFETY: `self.display` and `self.window` are live; restore default inherited cursor.
            unsafe {
                (self.x11.undefine_cursor)(self.display, self.window);
                (self.x11.flush)(self.display);
            }
            return;
        }
        let cursor = self.resolve_cursor(next);
        // SAFETY: `self.display` and `self.window` are live; `cursor` is a valid X11 cursor or 0.
        unsafe {
            if cursor != 0 {
                (self.x11.define_cursor)(self.display, self.window, cursor);
            } else {
                (self.x11.undefine_cursor)(self.display, self.window);
            }
            (self.x11.flush)(self.display);
        }
    }

    fn resolve_cursor(&mut self, kind: UiCursor) -> Cursor {
        let slot = &mut self.cursors[kind.index()];
        if *slot != 0 {
            return *slot;
        }
        if let Some(load_named) = self.x11.xcursor_library_load_cursor {
            for name in x11_cursor_names(kind) {
                // SAFETY: `self.display` is live and `name` is a static null-terminated ASCII CStr.
                let loaded = unsafe { load_named(self.display, name.as_ptr()) };
                if loaded != 0 {
                    *slot = loaded;
                    return loaded;
                }
            }
        }
        if let Some(shape) = x11_font_cursor_shape(kind) {
            // SAFETY: `self.display` is live and `shape` is a standard `<X11/cursorfont.h>` glyph id.
            let loaded = unsafe { (self.x11.create_font_cursor)(self.display, shape) };
            *slot = loaded;
            return loaded;
        }
        0
    }

    fn drain_events(&mut self) {
        let mut needs_paint = false;
        // SAFETY: `self.display` is live and accessed exclusively on the UI thread.
        while unsafe { (self.x11.pending)(self.display) } > 0 {
            let mut event = XEvent::default();
            // SAFETY: `self.display` is live and `event` is writable.
            unsafe { (self.x11.next_event)(self.display, &mut event) };
            if self.handle_event(&event) {
                needs_paint = true;
            }
        }
        if needs_paint {
            self.paint();
        }
    }

    fn handle_event(&mut self, event: &XEvent) -> bool {
        // SAFETY: `kind` is the common leading `c_int` tag of every `XEvent` union variant.
        let kind = unsafe { event.kind };
        match kind {
            EXPOSE => {
                // SAFETY: `kind == EXPOSE` guarantees `event.expose` is active.
                let ev = unsafe { event.expose };
                ev.count == 0
            }
            CONFIGURE_NOTIFY => {
                // SAFETY: `kind == CONFIGURE_NOTIFY` guarantees `event.configure` is active.
                let ev = unsafe { event.configure };
                if ev.width > 0 && ev.height > 0 {
                    self.surface.resize(ev.width, ev.height);
                    true
                } else {
                    false
                }
            }
            MOTION_NOTIFY => {
                // SAFETY: `kind == MOTION_NOTIFY` guarantees `event.motion` is active.
                let ev = unsafe { event.motion };
                let ctrl = (ev.state & CONTROL_MASK) != 0;
                self.ctrl_down = ctrl;
                let dirty = self.surface.on_mouse_move(ev.x, ev.y, ctrl);
                self.sync_cursor();
                dirty
            }
            BUTTON_PRESS => {
                // SAFETY: `kind == BUTTON_PRESS` guarantees `event.button` is active.
                let ev = unsafe { event.button };
                if ev.button != BUTTON1 {
                    return false;
                }
                let ctrl = (ev.state & CONTROL_MASK) != 0;
                let shift = (ev.state & SHIFT_MASK) != 0;
                self.ctrl_down = ctrl;
                let res = self.surface.on_mouse_down(ev.x, ev.y, ctrl, shift);
                self.sync_cursor();
                if self.surface.is_text_input_active() {
                    // SAFETY: `self.display` and `self.window` are live; claim X11 focus while editing.
                    unsafe {
                        (self.x11.set_input_focus)(
                            self.display,
                            self.window,
                            REVERT_TO_PARENT,
                            CURRENT_TIME,
                        );
                    }
                }
                if res.open_file_dialog {
                    if let Some(path) = open_wav_file_dialog() {
                        return self.surface.load_file_into_selected_pad(&path);
                    }
                    return false;
                }
                res.dirty
            }
            BUTTON_RELEASE => {
                // SAFETY: `kind == BUTTON_RELEASE` guarantees `event.button` is active.
                let ev = unsafe { event.button };
                if ev.button != BUTTON1 {
                    return false;
                }
                self.ctrl_down = (ev.state & CONTROL_MASK) != 0;
                let dirty = self.surface.on_mouse_up();
                self.sync_cursor();
                if let Some(url) = self.surface.take_pending_url() {
                    open_url(url);
                }
                if self.surface.is_text_input_active() {
                    // SAFETY: `self.display` and `self.window` are live; ensure focus after click-to-edit.
                    unsafe {
                        (self.x11.set_input_focus)(
                            self.display,
                            self.window,
                            REVERT_TO_PARENT,
                            CURRENT_TIME,
                        );
                    }
                }
                dirty
            }
            KEY_PRESS | KEY_RELEASE => {
                // SAFETY: `kind` is `KEY_PRESS` or `KEY_RELEASE`, so `event.key` is active.
                let mut ev = unsafe { event.key };
                let ctrl = (ev.state & CONTROL_MASK) != 0;
                self.ctrl_down = ctrl;
                let mut buf = [0u8; 32];
                let mut keysym: KeySym = 0;
                // SAFETY: `ev` is a valid `XKeyEvent` and `buf` holds `buf.len()` writable bytes.
                let count = unsafe {
                    (self.x11.lookup_string)(
                        &mut ev,
                        buf.as_mut_ptr().cast::<c_char>(),
                        i32::try_from(buf.len()).unwrap_or(32),
                        &mut keysym,
                        ptr::null_mut(),
                    )
                };
                let len = usize::try_from(count).unwrap_or(0).min(buf.len());
                if let Some(text) = x11_key_to_slint_text(keysym, &buf[..len]) {
                    if kind == KEY_PRESS {
                        self.surface.on_key_pressed(&text)
                    } else {
                        self.surface.on_key_released(&text)
                    }
                } else {
                    false
                }
            }
            FOCUS_OUT => self.surface.on_focus_lost(),
            ENTER_NOTIFY => {
                // SAFETY: `kind == ENTER_NOTIFY` guarantees `event.crossing` is active.
                let ev = unsafe { event.crossing };
                self.ctrl_down = (ev.state & CONTROL_MASK) != 0;
                false
            }
            LEAVE_NOTIFY => {
                // SAFETY: `kind == LEAVE_NOTIFY` guarantees `event.crossing` is active.
                let ev = unsafe { event.crossing };
                self.ctrl_down = (ev.state & CONTROL_MASK) != 0;
                let dirty = self.surface.on_mouse_leave();
                self.sync_cursor();
                dirty
            }
            CLIENT_MESSAGE => {
                // SAFETY: `kind == CLIENT_MESSAGE` guarantees `event.client` is active.
                let ev = unsafe { event.client };
                self.handle_client_message(&ev);
                false
            }
            SELECTION_NOTIFY => {
                // SAFETY: `kind == SELECTION_NOTIFY` guarantees `event.selection` is active.
                let ev = unsafe { event.selection };
                self.handle_selection_notify(&ev)
            }
            _ => false,
        }
    }

    fn query_ctrl_state(&mut self) -> bool {
        let mut root_ret: Window = 0;
        let mut child_ret: Window = 0;
        let mut root_x: c_int = 0;
        let mut root_y: c_int = 0;
        let mut win_x: c_int = 0;
        let mut win_y: c_int = 0;
        let mut mask: c_uint = 0;
        // SAFETY: `self.display` and `self.window` are live and all out pointers are valid.
        let ok = unsafe {
            (self.x11.query_pointer)(
                self.display,
                self.window,
                &mut root_ret,
                &mut child_ret,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask,
            )
        };
        if ok != 0 {
            self.ctrl_down = (mask & CONTROL_MASK) != 0;
        }
        self.ctrl_down
    }

    fn on_timer(&mut self) {
        self.drain_events();
        let ctrl = self.query_ctrl_state();
        if self.surface.on_timer(ctrl) {
            self.paint();
        }
    }

    fn handle_client_message(&mut self, msg: &XClientMessageEvent) {
        // SAFETY: All XDND client messages use 32-bit `c_long` data elements.
        let data = unsafe { msg.data.l };
        if msg.message_type == self.atoms.enter {
            let source = data[0].cast_unsigned() as Window;
            let has_type_list = (data[1] & 1) != 0;
            let accepts = if has_type_list {
                self.source_offers_uri_list(source)
            } else {
                data[2..5]
                    .iter()
                    .any(|&atom| atom.cast_unsigned() as Atom == self.atoms.uri_list)
            };
            self.xdnd_source = source;
            self.xdnd_accepts = accepts;
        } else if msg.message_type == self.atoms.position {
            let source = data[0].cast_unsigned() as Window;
            let (root_x, root_y) = decode_xdnd_root_xy(data[2]);
            let (local_x, local_y) = self.translate_root_to_window(root_x, root_y);
            self.xdnd_source = source;
            self.xdnd_drop_x = local_x;
            self.xdnd_drop_y = local_y;
            self.send_xdnd_status(source, self.xdnd_accepts);
        } else if msg.message_type == self.atoms.drop_msg {
            let source = data[0].cast_unsigned() as Window;
            self.xdnd_source = source;
            if self.xdnd_accepts {
                let raw_time = data[2].cast_unsigned() as Time;
                let time = if raw_time == 0 {
                    CURRENT_TIME
                } else {
                    raw_time
                };
                // SAFETY: `self.display` and `self.window` are live.
                unsafe {
                    (self.x11.convert_selection)(
                        self.display,
                        self.atoms.selection,
                        self.atoms.uri_list,
                        self.atoms.drop_property,
                        self.window,
                        time,
                    );
                    (self.x11.flush)(self.display);
                }
            } else {
                self.send_xdnd_finished(source, false);
            }
        }
    }

    fn source_offers_uri_list(&self, source: Window) -> bool {
        let mut actual_type: Atom = 0;
        let mut actual_format: c_int = 0;
        let mut nitems: c_ulong = 0;
        let mut bytes_after: c_ulong = 0;
        let mut prop_data: *mut u8 = ptr::null_mut();

        // SAFETY: `self.display` is live and all output pointers are valid.
        let status = unsafe {
            (self.x11.get_window_property)(
                self.display,
                source,
                self.atoms.type_list,
                0,
                1024,
                0,
                XA_ATOM,
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut prop_data,
            )
        };
        if status != 0 || prop_data.is_null() {
            return false;
        }
        let found = if actual_format == 32 && nitems > 0 {
            let count = usize::try_from(nitems).unwrap_or(0);
            // SAFETY: Xlib guarantees format-32 property buffers contain `nitems` `c_ulong` atoms.
            let atoms = unsafe { std::slice::from_raw_parts(prop_data.cast::<c_ulong>(), count) };
            atoms.contains(&self.atoms.uri_list)
        } else {
            false
        };
        // SAFETY: `prop_data` was allocated by `XGetWindowProperty` and must be freed with `XFree`.
        unsafe { (self.x11.free)(prop_data.cast::<c_void>()) };
        found
    }

    fn translate_root_to_window(&self, root_x: i32, root_y: i32) -> (i32, i32) {
        let mut dest_x: c_int = 0;
        let mut dest_y: c_int = 0;
        let mut child: Window = 0;
        // SAFETY: `self.display`, `self.root`, and `self.window` are live.
        let ok = unsafe {
            (self.x11.translate_coordinates)(
                self.display,
                self.root,
                self.window,
                root_x,
                root_y,
                &mut dest_x,
                &mut dest_y,
                &mut child,
            )
        };
        if ok != 0 { (dest_x, dest_y) } else { (0, 0) }
    }

    fn send_xdnd_status(&self, target: Window, accept: bool) {
        if target == 0 {
            return;
        }
        let mut ev = XEvent {
            client: XClientMessageEvent {
                kind: CLIENT_MESSAGE,
                serial: 0,
                send_event: 1,
                display: self.display,
                window: target,
                message_type: self.atoms.status,
                format: 32,
                data: XClientMessageData {
                    l: [
                        self.window as c_long,
                        if accept { 1 } else { 0 },
                        0,
                        0,
                        if accept {
                            self.atoms.action_copy as c_long
                        } else {
                            0
                        },
                    ],
                },
            },
        };
        // SAFETY: `self.display` is live and `ev` is a fully initialized `ClientMessage`.
        unsafe {
            (self.x11.send_event)(self.display, target, 0, NO_EVENT_MASK, &mut ev);
            (self.x11.flush)(self.display);
        }
    }

    fn send_xdnd_finished(&self, target: Window, accepted: bool) {
        if target == 0 {
            return;
        }
        let mut ev = XEvent {
            client: XClientMessageEvent {
                kind: CLIENT_MESSAGE,
                serial: 0,
                send_event: 1,
                display: self.display,
                window: target,
                message_type: self.atoms.finished,
                format: 32,
                data: XClientMessageData {
                    l: [
                        self.window as c_long,
                        if accepted { 1 } else { 0 },
                        if accepted {
                            self.atoms.action_copy as c_long
                        } else {
                            0
                        },
                        0,
                        0,
                    ],
                },
            },
        };
        // SAFETY: `self.display` is live and `ev` is a fully initialized `ClientMessage`.
        unsafe {
            (self.x11.send_event)(self.display, target, 0, NO_EVENT_MASK, &mut ev);
            (self.x11.flush)(self.display);
        }
    }

    fn handle_selection_notify(&mut self, ev: &XSelectionEvent) -> bool {
        if ev.selection != self.atoms.selection {
            return false;
        }
        let mut dirty = false;
        let mut accepted = false;
        if ev.property != 0 {
            let mut actual_type: Atom = 0;
            let mut actual_format: c_int = 0;
            let mut nitems: c_ulong = 0;
            let mut bytes_after: c_ulong = 0;
            let mut prop_data: *mut u8 = ptr::null_mut();

            // SAFETY: `self.display` and `self.window` are live; `delete = 1` cleans up property.
            let status = unsafe {
                (self.x11.get_window_property)(
                    self.display,
                    self.window,
                    ev.property,
                    0,
                    16_384,
                    1,
                    ANY_PROPERTY_TYPE,
                    &mut actual_type,
                    &mut actual_format,
                    &mut nitems,
                    &mut bytes_after,
                    &mut prop_data,
                )
            };
            if status == 0 && !prop_data.is_null() {
                if actual_format == 8 && nitems > 0 {
                    let len = usize::try_from(nitems).unwrap_or(0);
                    // SAFETY: Format-8 property buffer has `len` initialized bytes.
                    let raw = unsafe { std::slice::from_raw_parts(prop_data, len) };
                    if let Some(path) = parse_xdnd_uri_list(raw) {
                        accepted = true;
                        dirty =
                            self.surface
                                .on_file_dropped(self.xdnd_drop_x, self.xdnd_drop_y, &path);
                    }
                }
                // SAFETY: `prop_data` was allocated by `XGetWindowProperty`.
                unsafe { (self.x11.free)(prop_data.cast::<c_void>()) };
            }
        }
        self.send_xdnd_finished(self.xdnd_source, accepted);
        dirty
    }
}

fn on_x11_fd(state: *mut c_void, _fd: i32) {
    // SAFETY: `RunLoopRegistration` clears `state` before `X11State` is dropped on the UI thread.
    let x11_state = unsafe { &mut *state.cast::<X11State>() };
    x11_state.drain_events();
}

fn on_x11_timer(state: *mut c_void) {
    // SAFETY: `RunLoopRegistration` clears `state` before `X11State` is dropped on the UI thread.
    let x11_state = unsafe { &mut *state.cast::<X11State>() };
    x11_state.on_timer();
}

fn open_wav_file_dialog() -> Option<String> {
    let zenity = Command::new("zenity")
        .args([
            "--file-selection",
            "--title=Load WAV Sample",
            "--file-filter=WAV Audio (*.wav) | *.wav *.WAV",
            "--file-filter=All Files | *",
        ])
        .output();

    match zenity {
        Ok(out) => {
            return if out.status.success() {
                parse_file_dialog_output(&out.stdout)
            } else {
                None
            };
        }
        Err(err) if err.kind() != ErrorKind::NotFound => return None,
        Err(_) => {}
    }

    let kdialog = Command::new("kdialog")
        .args([
            "--getopenfilename",
            ".",
            "*.wav *.WAV|WAV Audio (*.wav)\n*|All Files",
            "--title",
            "Load WAV Sample",
        ])
        .output()
        .ok()?;
    if kdialog.status.success() {
        parse_file_dialog_output(&kdialog.stdout)
    } else {
        None
    }
}

pub(crate) struct NativeWindow {
    run_loop: Option<RunLoopRegistration>,
    state_ptr: *mut X11State,
}

// SAFETY: `NativeWindow` is only accessed on the DAW UI thread per VST3 `IPlugView` contract.
unsafe impl Send for NativeWindow {}

impl NativeWindow {
    pub(crate) fn create(
        parent: *mut c_void,
        frame: *mut c_void,
        width: i32,
        height: i32,
        bridge: Arc<SharedAudioBridge>,
    ) -> Option<Self> {
        let parent_window = parent as usize as Window;
        if parent_window == 0 {
            return None;
        }
        let x11 = X11Lib::get()?;

        let w = width.max(1);
        let h = height.max(1);
        let uw = u32::try_from(w).unwrap_or(1);
        let uh = u32::try_from(h).unwrap_or(1);
        let surface = ViewSurface::new(w, h, bridge)?;

        // SAFETY: Passing null opens the default `DISPLAY` connection.
        let display = unsafe { (x11.open_display)(ptr::null()) };
        if display.is_null() {
            return None;
        }

        let mut parent_attrs = XWindowAttributes::default();
        // SAFETY: `display` is live and `parent_window` is the host X11 parent window.
        let got_attrs =
            unsafe { (x11.get_window_attributes)(display, parent_window, &mut parent_attrs) };

        // SAFETY: `display` is live.
        let screen = unsafe { (x11.default_screen)(display) };
        let (depth, visual, colormap, root) =
            if got_attrs != 0 && !parent_attrs.visual.is_null() && parent_attrs.depth > 0 {
                (
                    parent_attrs.depth,
                    parent_attrs.visual,
                    parent_attrs.colormap,
                    parent_attrs.root,
                )
            } else {
                // SAFETY: `display` and `screen` are valid.
                unsafe {
                    (
                        (x11.default_depth)(display, screen),
                        (x11.default_visual)(display, screen),
                        (x11.default_colormap)(display, screen),
                        parent_window,
                    )
                }
            };

        if visual.is_null() {
            // SAFETY: Close `display` on early failure.
            unsafe { (x11.close_display)(display) };
            return None;
        }

        // SAFETY: `visual` was checked non-null above.
        let (red_mask, green_mask, blue_mask) = unsafe {
            let v = &*visual;
            (v.red_mask, v.green_mask, v.blue_mask)
        };

        let mut swa = XSetWindowAttributes {
            background_pixmap: 0,
            border_pixel: 0,
            event_mask: EXPOSURE_MASK
                | BUTTON_PRESS_MASK
                | BUTTON_RELEASE_MASK
                | POINTER_MOTION_MASK
                | STRUCTURE_NOTIFY_MASK
                | KEY_PRESS_MASK
                | KEY_RELEASE_MASK
                | FOCUS_CHANGE_MASK
                | ENTER_WINDOW_MASK
                | LEAVE_WINDOW_MASK,
            colormap,
            ..XSetWindowAttributes::default()
        };
        let mut value_mask = CW_BACK_PIXMAP | CW_BORDER_PIXEL | CW_EVENT_MASK;
        if colormap != 0 {
            value_mask |= CW_COLORMAP;
        }

        // SAFETY: `display`, `parent_window`, `visual`, and `swa` are initialized and valid.
        let window = unsafe {
            (x11.create_window)(
                display,
                parent_window,
                0,
                0,
                uw,
                uh,
                0,
                depth,
                INPUT_OUTPUT,
                visual,
                value_mask,
                &mut swa,
            )
        };
        if window == 0 {
            // SAFETY: Close `display` when window creation fails.
            unsafe { (x11.close_display)(display) };
            return None;
        }

        // SAFETY: `display` and `window` are live.
        let gc = unsafe { (x11.create_gc)(display, window, 0, ptr::null_mut()) };
        if gc.is_null() {
            // SAFETY: Clean up `window` and `display` on GC allocation failure.
            unsafe {
                (x11.destroy_window)(display, window);
                (x11.close_display)(display);
            }
            return None;
        }

        // SAFETY: `display` is live.
        let atoms = unsafe { XdndAtoms::intern_all(x11, display) };
        let xdnd_version: c_long = 5;
        // SAFETY: Xlib `XChangeProperty` with format 32 reads one `c_long` for `nelements = 1`.
        unsafe {
            (x11.change_property)(
                display,
                window,
                atoms.aware,
                XA_ATOM,
                32,
                PROP_MODE_REPLACE,
                ptr::from_ref(&xdnd_version).cast::<u8>(),
                1,
            );
            (x11.map_window)(display, window);
            (x11.flush)(display);
        }

        let state_ptr = Box::into_raw(Box::new(X11State {
            x11,
            display,
            root,
            window,
            gc,
            depth,
            red_mask,
            green_mask,
            blue_mask,
            surface,
            pixel_scratch: Vec::new(),
            ctrl_down: false,
            active_cursor: UiCursor::Default,
            cursors: [0; UiCursor::COUNT],
            atoms,
            xdnd_source: 0,
            xdnd_drop_x: 0,
            xdnd_drop_y: 0,
            xdnd_accepts: false,
        }));

        // SAFETY: `state_ptr` is uniquely owned here on the UI thread; paint initial frame.
        unsafe { (*state_ptr).paint() };

        // SAFETY: `display` is live and `XConnectionNumber` returns its X11 socket fd.
        let x11_fd = unsafe { (x11.connection_number)(display) };
        // SAFETY: `frame` is the host `IPlugFrame` (or null) and `state_ptr` stays valid until `destroy`.
        let run_loop = unsafe {
            RunLoopRegistration::attach(
                frame,
                x11_fd,
                TIMER_INTERVAL_MS,
                state_ptr.cast::<c_void>(),
                on_x11_fd,
                on_x11_timer,
            )
        };

        Some(Self {
            run_loop,
            state_ptr,
        })
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        if self.state_ptr.is_null() {
            return;
        }
        let w = width.max(1);
        let h = height.max(1);
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        state.surface.resize(w, h);
        let uw = u32::try_from(w).unwrap_or(1);
        let uh = u32::try_from(h).unwrap_or(1);
        // SAFETY: `state.display` and `state.window` are live.
        unsafe {
            (state.x11.resize_window)(state.display, state.window, uw, uh);
        }
        state.paint();
    }

    #[must_use]
    pub(crate) fn is_text_input_active(&self) -> bool {
        if self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        unsafe { (*self.state_ptr).surface.is_text_input_active() }
    }

    pub(crate) fn on_key_pressed(&mut self, text: &str) -> bool {
        if self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_pressed(text);
        if consumed {
            state.paint();
        }
        consumed
    }

    pub(crate) fn on_key_released(&mut self, text: &str) -> bool {
        if self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_released(text);
        if consumed {
            state.paint();
        }
        consumed
    }

    pub(crate) fn on_focus_lost(&mut self) {
        if self.state_ptr.is_null() {
            return;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        if state.surface.on_focus_lost() {
            state.paint();
        }
    }

    pub(crate) fn destroy(&mut self) {
        if let Some(mut rl) = self.run_loop.take() {
            rl.detach();
        }
        if !self.state_ptr.is_null() {
            // SAFETY: RunLoop callbacks are detached above, so `state_ptr` is uniquely owned here.
            let state = unsafe { Box::from_raw(self.state_ptr) };
            self.state_ptr = ptr::null_mut();
            // SAFETY: `state.display`, `state.window`, `state.gc`, and cached cursors are live and destroyed in order.
            unsafe {
                (state.x11.undefine_cursor)(state.display, state.window);
                for cursor in state.cursors {
                    if cursor != 0 {
                        (state.x11.free_cursor)(state.display, cursor);
                    }
                }
                (state.x11.free_gc)(state.display, state.gc);
                (state.x11.destroy_window)(state.display, state.window);
                (state.x11.flush)(state.display);
                (state.x11.close_display)(state.display);
            }
        }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_only_x11_embed_window_id() {
        assert!(is_platform_type_supported(b"X11EmbedWindowID"));
        assert!(!is_platform_type_supported(b"HWND"));
        assert!(!is_platform_type_supported(b"NSView"));
        assert!(!is_platform_type_supported(b""));
    }

    #[test]
    fn rejects_null_parent_window_cleanly() {
        let bridge = Arc::new(SharedAudioBridge::new());
        assert!(NativeWindow::create(ptr::null_mut(), ptr::null_mut(), 640, 480, bridge).is_none());
    }

    #[test]
    fn resolves_all_xlib_symbols_when_libx11_is_installed() {
        if X11Lib::library_present() {
            assert!(
                X11Lib::get().is_some(),
                "libX11 is installed but one or more Xlib symbols failed to resolve"
            );
        }
    }

    #[test]
    fn creates_resizes_and_destroys_real_x11_child_window_when_display_is_available() {
        let Some(x11) = X11Lib::get() else {
            return;
        };
        // SAFETY: Probe whether an X server is reachable on `DISPLAY`.
        let host_display = unsafe { (x11.open_display)(ptr::null()) };
        if host_display.is_null() {
            return;
        }

        // SAFETY: `host_display` is live; query root window and create an unmapped host parent.
        let parent = unsafe {
            let screen = (x11.default_screen)(host_display);
            let depth = (x11.default_depth)(host_display, screen);
            let visual = (x11.default_visual)(host_display, screen);
            let colormap = (x11.default_colormap)(host_display, screen);
            let root = ffi::default_root_window(host_display, screen);
            let mut swa = XSetWindowAttributes {
                border_pixel: 0,
                colormap,
                ..XSetWindowAttributes::default()
            };
            let win = (x11.create_window)(
                host_display,
                root,
                0,
                0,
                640,
                480,
                0,
                depth,
                INPUT_OUTPUT,
                visual,
                CW_BORDER_PIXEL | CW_COLORMAP,
                &mut swa,
            );
            ffi::sync_display(host_display);
            win
        };
        assert_ne!(parent, 0);

        let bridge = Arc::new(SharedAudioBridge::new());
        let mut child = NativeWindow::create(
            parent as usize as *mut c_void,
            ptr::null_mut(),
            640,
            480,
            bridge,
        )
        .expect("NativeWindow::create should succeed against a live X11 parent");

        child.resize(800, 500);
        // SAFETY: `child.state_ptr` is live; flush and exercise timer + event drain paths.
        unsafe {
            let state = &mut *child.state_ptr;
            state.on_timer();
            ffi::sync_display(state.display);
        }

        child.destroy();

        // SAFETY: Tear down the test host parent window and display connection.
        unsafe {
            (x11.destroy_window)(host_display, parent);
            ffi::sync_display(host_display);
            (x11.close_display)(host_display);
        }
    }
}
