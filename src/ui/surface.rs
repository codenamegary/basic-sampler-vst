//! Platform-agnostic surface combining a Slint `MinimalSoftwareWindow` with `UiState`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{LogicalPosition, PhysicalSize};

use super::platform::{XrgbPixel, ensure_software_platform, take_last_created_window};
use super::{NUM_PADS, SamplerWindow, UiMouseResult, UiState, bind_window};
use crate::bridge::SharedAudioBridge;

/// Shared Slint UI + software pixel surface used by OS window backends (Win32, X11, macOS).
pub(crate) struct ViewSurface {
    window: SamplerWindow,
    adapter: Rc<MinimalSoftwareWindow>,
    state: Rc<RefCell<UiState>>,
    xrgb_buf: Vec<XrgbPixel>,
    pixels: Vec<u32>,
    width: i32,
    height: i32,
    last_pos: LogicalPosition,
    dirty: bool,
}

impl ViewSurface {
    #[must_use]
    pub(crate) fn new(width: i32, height: i32, bridge: Arc<SharedAudioBridge>) -> Self {
        ensure_software_platform();

        let w = width.max(1);
        let h = height.max(1);
        let window = SamplerWindow::new().expect("create Slint SamplerWindow");
        let adapter = take_last_created_window()
            .expect("SamplerSlintPlatform must create a MinimalSoftwareWindow");

        adapter.set_size(PhysicalSize::new(
            u32::try_from(w).unwrap_or(1),
            u32::try_from(h).unwrap_or(1),
        ));
        let state = bind_window(&window, bridge);

        let pixel_count = usize::try_from(w).unwrap_or(1) * usize::try_from(h).unwrap_or(1);
        let mut surface = Self {
            window,
            adapter,
            state,
            xrgb_buf: vec![XrgbPixel(0); pixel_count],
            pixels: vec![0; pixel_count],
            width: w,
            height: h,
            last_pos: LogicalPosition::new(0.0, 0.0),
            dirty: true,
        };
        surface.render_now();
        surface
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        let w = width.max(1);
        let h = height.max(1);
        self.width = w;
        self.height = h;
        self.adapter.set_size(PhysicalSize::new(
            u32::try_from(w).unwrap_or(1),
            u32::try_from(h).unwrap_or(1),
        ));
        let pixel_count = usize::try_from(w).unwrap_or(1) * usize::try_from(h).unwrap_or(1);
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

    fn render_now(&mut self) {
        let stride = usize::try_from(self.width).unwrap_or(1);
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
