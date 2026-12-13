//! Platform-agnostic surface combining `SamplerUi`, a software `Framebuffer`, and dirty tracking.

use std::sync::Arc;

use super::{SamplerUi, UiMouseResult};
use crate::bridge::SharedAudioBridge;
use crate::draw::Framebuffer;

/// Shared UI + framebuffer bundle used by OS window backends (Win32, X11, macOS).
pub(crate) struct ViewSurface {
    ui: SamplerUi,
    fb: Framebuffer,
    dirty: bool,
}

impl ViewSurface {
    #[must_use]
    pub(crate) fn new(width: i32, height: i32, bridge: Arc<SharedAudioBridge>) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let mut ui = SamplerUi::new(bridge);
        ui.resize(w, h);
        let mut fb = Framebuffer::new(
            usize::try_from(w).unwrap_or(1),
            usize::try_from(h).unwrap_or(1),
        );
        ui.render(&mut fb);
        Self {
            ui,
            fb,
            dirty: false,
        }
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        let w = width.max(1);
        let h = height.max(1);
        self.ui.resize(w, h);
        self.fb.resize(
            usize::try_from(w).unwrap_or(1),
            usize::try_from(h).unwrap_or(1),
        );
        self.dirty = true;
    }

    pub(crate) fn on_timer(&mut self, ctrl_held: bool) -> bool {
        if self.ui.on_timer(ctrl_held) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn on_mouse_move(&mut self, x: i32, y: i32, ctrl_held: bool) -> bool {
        if self.ui.on_mouse_move(x, y, ctrl_held) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn on_mouse_down(
        &mut self,
        x: i32,
        y: i32,
        ctrl_held: bool,
        shift_held: bool,
    ) -> UiMouseResult {
        let res = self.ui.on_mouse_down(x, y, ctrl_held, shift_held);
        if res.dirty {
            self.dirty = true;
        }
        res
    }

    pub(crate) fn on_mouse_up(&mut self) -> bool {
        if self.ui.on_mouse_up() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn load_file_into_selected_pad(&mut self, path: &str) -> bool {
        if self.ui.load_file_into_selected_pad(path) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub(crate) fn on_file_dropped(&mut self, x: i32, y: i32, path: &str) -> bool {
        if self.ui.on_file_dropped(x, y, path) {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Re-renders the framebuffer if dirty and returns the pixel slice with its dimensions.
    pub(crate) fn present_pixels(&mut self) -> (&[u32], i32, i32) {
        if self.dirty {
            self.ui.render(&mut self.fb);
            self.dirty = false;
        }
        let w = i32::try_from(self.fb.width()).unwrap_or(0);
        let h = i32::try_from(self.fb.height()).unwrap_or(0);
        (self.fb.pixels(), w, h)
    }
}
