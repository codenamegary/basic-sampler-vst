//! Platform-agnostic surface combining `SamplerSoftwareWindow` with `UiState`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, SharedString};

use super::platform::{
    SamplerSoftwareWindow, UiCursor, XrgbPixel, ensure_software_platform, take_last_created_window,
};
use super::{NUM_PADS, SamplerWindow, UiMouseResult, UiState, UrlOpenMode, bind_window};
use crate::bridge::SharedAudioBridge;

/// Upper bound per dimension to prevent overflow or runaway allocation from hostile host rects.
const MAX_SURFACE_DIM: i32 = 8192;

fn checked_pixel_count(width: i32, height: i32) -> Option<(i32, i32, usize)> {
    let w = width.clamp(1, MAX_SURFACE_DIM);
    let h = height.clamp(1, MAX_SURFACE_DIM);
    let uw = usize::try_from(w).ok()?;
    let uh = usize::try_from(h).ok()?;
    let count = uw.checked_mul(uh)?;
    Some((w, h, count))
}

/// Shared Slint UI + software pixel surface used by OS window backends (Win32, X11, macOS).
pub(crate) struct ViewSurface {
    window: SamplerWindow,
    adapter: Rc<SamplerSoftwareWindow>,
    state: Rc<RefCell<UiState>>,
    xrgb_buf: Vec<XrgbPixel>,
    pixels: Vec<u32>,
    width: i32,
    height: i32,
    last_pos: LogicalPosition,
    consumed_exit_key: Option<SharedString>,
    dirty: bool,
}

impl ViewSurface {
    /// Creates a new Slint software surface, returning `None` if initialization fails.
    #[must_use]
    pub(crate) fn new(width: i32, height: i32, bridge: Arc<SharedAudioBridge>) -> Option<Self> {
        ensure_software_platform();

        let (w, h, pixel_count) = checked_pixel_count(width, height)?;
        let window = SamplerWindow::new().ok()?;
        let adapter = take_last_created_window()?;

        adapter.set_window_size(PhysicalSize::new(
            u32::try_from(w).ok()?,
            u32::try_from(h).ok()?,
        ));
        let state = bind_window(&window, bridge, UrlOpenMode::Deferred { pending: None });

        let mut surface = Self {
            window,
            adapter,
            state,
            xrgb_buf: vec![XrgbPixel(0); pixel_count],
            pixels: vec![0; pixel_count],
            width: w,
            height: h,
            last_pos: LogicalPosition::new(0.0, 0.0),
            consumed_exit_key: None,
            dirty: true,
        };
        surface.render_now();
        Some(surface)
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        let Some((w, h, pixel_count)) = checked_pixel_count(width, height) else {
            return;
        };
        let (Ok(uw), Ok(uh)) = (u32::try_from(w), u32::try_from(h)) else {
            return;
        };
        self.width = w;
        self.height = h;
        self.adapter.set_window_size(PhysicalSize::new(uw, uh));
        self.xrgb_buf.resize(pixel_count, XrgbPixel(0));
        self.pixels.resize(pixel_count, 0);
        self.dirty = true;
    }

    pub(crate) fn on_timer(&mut self, ctrl_held: bool) -> bool {
        slint::platform::update_timers_and_animations();
        let changed = {
            let mut st = self.state.borrow_mut();
            let c = st.on_timer(ctrl_held);
            if c {
                st.sync_window(&self.window);
            }
            c
        };
        if changed || self.adapter.has_active_animations() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn on_mouse_move(&mut self, x: i32, y: i32, ctrl_held: bool) -> bool {
        let pos = LogicalPosition::new(x as f32, y as f32);
        self.last_pos = pos;
        {
            let mut st = self.state.borrow_mut();
            if st.ctrl_held != ctrl_held {
                st.ctrl_held = ctrl_held;
                st.sync_window(&self.window);
            }
        }
        self.adapter
            .dispatch_event(WindowEvent::PointerMoved { position: pos });
        self.sync_zone_cursor();
        self.dirty = true;
        true
    }

    pub(crate) fn on_mouse_down(
        &mut self,
        x: i32,
        y: i32,
        ctrl_held: bool,
        shift_held: bool,
    ) -> UiMouseResult {
        let pos = LogicalPosition::new(x as f32, y as f32);
        self.last_pos = pos;
        {
            let mut st = self.state.borrow_mut();
            st.ctrl_held = ctrl_held;
            st.shift_held = shift_held;
            st.open_file_dialog_requested = false;
            st.sync_window(&self.window);
        }
        self.adapter
            .dispatch_event(WindowEvent::PointerMoved { position: pos });
        self.adapter.dispatch_event(WindowEvent::PointerPressed {
            position: pos,
            button: PointerEventButton::Left,
        });
        self.sync_zone_cursor();

        let open_file_dialog = {
            let mut st = self.state.borrow_mut();
            let req = st.open_file_dialog_requested;
            st.open_file_dialog_requested = false;
            req
        };
        self.dirty = true;
        UiMouseResult {
            dirty: true,
            open_file_dialog,
        }
    }

    pub(crate) fn on_mouse_up(&mut self) -> bool {
        self.adapter.dispatch_event(WindowEvent::PointerReleased {
            position: self.last_pos,
            button: PointerEventButton::Left,
        });
        self.sync_zone_cursor();
        self.dirty = true;
        true
    }

    pub(crate) fn on_mouse_leave(&mut self) -> bool {
        self.adapter.dispatch_event(WindowEvent::PointerExited);
        {
            let mut st = self.state.borrow_mut();
            st.zone_rail_hovered = false;
        }
        self.adapter.set_cursor(UiCursor::Default);
        self.dirty = true;
        true
    }

    /// Returns the OS cursor shape requested for the current pointer position and drag state.
    #[inline]
    #[must_use]
    pub(crate) fn cursor(&self) -> UiCursor {
        self.adapter.cursor()
    }

    fn sync_zone_cursor(&self) {
        if let Some(cursor) = self.state.borrow().active_zone_cursor() {
            self.adapter.set_cursor(cursor);
        }
    }

    /// Returns whether a UI click queued a URL to open after the event handler unwinds.
    #[cfg(any(target_os = "windows", test))]
    #[must_use]
    pub(crate) fn has_pending_url(&self) -> bool {
        matches!(
            self.state.borrow().url_open_mode,
            UrlOpenMode::Deferred { pending: Some(_) }
        )
    }

    /// Takes any queued URL so the host backend can open it outside Slint's event dispatch.
    #[must_use]
    pub(crate) fn take_pending_url(&mut self) -> Option<&'static str> {
        match &mut self.state.borrow_mut().url_open_mode {
            UrlOpenMode::Deferred { pending } => pending.take(),
            #[cfg(any(feature = "preview", test))]
            UrlOpenMode::Immediate(_) => None,
        }
    }

    #[must_use]
    pub(crate) fn is_text_input_active(&self) -> bool {
        self.window.get_editing_pad_name() || self.window.get_editing_preset_name()
    }

    pub(crate) fn on_key_pressed(&mut self, text: &str) -> bool {
        if !self.is_text_input_active() {
            return false;
        }
        let key = SharedString::from(text);
        self.adapter
            .dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        if !self.is_text_input_active() {
            self.consumed_exit_key = Some(key);
        }
        self.dirty = true;
        true
    }

    pub(crate) fn on_key_released(&mut self, text: &str) -> bool {
        let key = SharedString::from(text);
        let matches_exit = self.consumed_exit_key.as_ref() == Some(&key);
        if !self.is_text_input_active() && !matches_exit {
            return false;
        }
        if matches_exit {
            self.consumed_exit_key = None;
        }
        self.adapter
            .dispatch_event(WindowEvent::KeyReleased { text: key });
        self.dirty = true;
        true
    }

    pub(crate) fn on_focus_lost(&mut self) -> bool {
        self.consumed_exit_key = None;
        if !self.is_text_input_active() {
            return false;
        }
        self.window.invoke_commit_pad_rename();
        self.window.invoke_cancel_preset_edit();
        self.dirty = true;
        true
    }

    pub(crate) fn load_file_into_selected_pad(&mut self, path: &str) -> bool {
        let mut st = self.state.borrow_mut();
        let idx = st.selected_pad;
        st.load_file_into_pad(idx, path);
        st.sync_window(&self.window);
        self.dirty = true;
        true
    }

    pub(crate) fn on_file_dropped(&mut self, x: i32, y: i32, path: &str) -> bool {
        let mut st = self.state.borrow_mut();
        let target = pad_index_at(x, y).unwrap_or(st.selected_pad);
        st.load_file_into_pad(target, path);
        st.sync_window(&self.window);
        self.dirty = true;
        true
    }

    /// Re-renders the Slint software framebuffer if dirty and returns the `0x00RRGGBB` pixel slice.
    pub(crate) fn present_pixels(&mut self) -> (&[u32], i32, i32) {
        if self.dirty {
            self.render_now();
            self.dirty = false;
        }
        (&self.pixels, self.width, self.height)
    }

    /// Exposes the current Slint `zone-cursor-mode` property for unit tests.
    #[cfg(test)]
    pub(super) fn zone_cursor_mode(&self) -> i32 {
        self.window.get_zone_cursor_mode()
    }

    #[cfg(test)]
    pub(super) fn preset_name(&self) -> String {
        self.window.get_preset_name().to_string()
    }

    #[cfg(test)]
    pub(super) fn preset_modified(&self) -> bool {
        self.window.get_preset_modified()
    }

    #[cfg(test)]
    pub(super) fn preset_is_factory(&self) -> bool {
        self.window.get_preset_is_factory()
    }

    #[cfg(test)]
    pub(super) fn preset_menu_open(&self) -> bool {
        self.window.get_preset_menu_open()
    }

    #[cfg(test)]
    pub(super) fn sidechain_active(&self) -> bool {
        self.window.get_sidechain_active()
    }

    #[cfg(test)]
    pub(super) fn recording(&self) -> bool {
        self.window.get_recording()
    }

    #[cfg(test)]
    pub(super) fn recording_blink_on(&self) -> bool {
        self.window.get_recording_blink_on()
    }

    #[cfg(test)]
    pub(super) fn set_url_opener(&mut self, opener: impl Fn(&str) + 'static) {
        self.state.borrow_mut().url_open_mode = UrlOpenMode::Immediate(Rc::new(opener));
    }

    #[cfg(test)]
    pub(super) fn state_handle(&self) -> Rc<RefCell<UiState>> {
        Rc::clone(&self.state)
    }

    fn render_now(&mut self) {
        let Ok(stride) = usize::try_from(self.width) else {
            return;
        };
        let redrawn = self.adapter.draw_if_needed(|renderer| {
            renderer.render(&mut self.xrgb_buf, stride);
        });
        if redrawn {
            for (dst, src) in self.pixels.iter_mut().zip(self.xrgb_buf.iter()) {
                *dst = src.0;
            }
        }
    }
}

fn pad_index_at(x: i32, y: i32) -> Option<usize> {
    if !(18..302).contains(&x) || !(92..386).contains(&y) {
        return None;
    }
    let col = usize::from(x >= 160);
    let row = usize::try_from((y - 92) / 76).ok()?;
    let idx = row * 2 + col;
    (idx < NUM_PADS).then_some(idx)
}
