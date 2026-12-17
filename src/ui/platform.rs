//! Per-thread Slint software `Platform` adapter, `UiCursor` mapping, and `0x00RRGGBB` `TargetPixel`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use i_slint_core::InternalToken;
use i_slint_core::cursor::{MouseCursorHandling, MouseCursorInner};
use i_slint_core::items::BuiltInMouseCursor;
use i_slint_core::window::WindowAdapterInternal;
use slint::platform::software_renderer::{
    PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer, TargetPixel,
};
use slint::platform::{Platform, Renderer, WindowAdapter, WindowEvent};
use slint::{PhysicalSize, PlatformError, Window, WindowSize};

thread_local! {
    static PLATFORM_INSTALLED: Cell<bool> = const { Cell::new(false) };
    static LAST_CREATED_WINDOW: RefCell<Option<Rc<SamplerSoftwareWindow>>> = const { RefCell::new(None) };
}

/// Platform-agnostic mouse cursor shapes emitted by the Slint UI.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UiCursor {
    #[default]
    Default = 0,
    Pointer = 1,
    EwResize = 2,
    NsResize = 3,
    Grab = 4,
    Grabbing = 5,
    Text = 6,
    NotAllowed = 7,
}

impl UiCursor {
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    pub(crate) const COUNT: usize = 8;

    #[cfg(any(target_os = "windows", test))]
    pub(crate) const ALL: [Self; Self::COUNT] = [
        Self::Default,
        Self::Pointer,
        Self::EwResize,
        Self::NsResize,
        Self::Grab,
        Self::Grabbing,
        Self::Text,
        Self::NotAllowed,
    ];

    /// Returns a dense `0..COUNT` index for fixed-size platform cursor caches.
    #[cfg(any(target_os = "windows", target_os = "linux", test))]
    #[inline]
    #[must_use]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Default => 0,
            Self::Pointer => 1,
            Self::EwResize => 2,
            Self::NsResize => 3,
            Self::Grab => 4,
            Self::Grabbing => 5,
            Self::Text => 6,
            Self::NotAllowed => 7,
        }
    }

    #[must_use]
    fn from_slint(cursor: &MouseCursorInner) -> Self {
        match cursor {
            MouseCursorInner::BuiltIn(BuiltInMouseCursor::Pointer) => Self::Pointer,
            MouseCursorInner::BuiltIn(
                BuiltInMouseCursor::EwResize
                | BuiltInMouseCursor::EResize
                | BuiltInMouseCursor::WResize
                | BuiltInMouseCursor::ColResize,
            ) => Self::EwResize,
            MouseCursorInner::BuiltIn(
                BuiltInMouseCursor::NsResize
                | BuiltInMouseCursor::NResize
                | BuiltInMouseCursor::SResize
                | BuiltInMouseCursor::RowResize,
            ) => Self::NsResize,
            MouseCursorInner::BuiltIn(BuiltInMouseCursor::Grab) => Self::Grab,
            MouseCursorInner::BuiltIn(BuiltInMouseCursor::Grabbing | BuiltInMouseCursor::Move) => {
                Self::Grabbing
            }
            MouseCursorInner::BuiltIn(BuiltInMouseCursor::Text) => Self::Text,
            MouseCursorInner::BuiltIn(
                BuiltInMouseCursor::NotAllowed | BuiltInMouseCursor::NoDrop,
            ) => Self::NotAllowed,
            // Foreign `#[non_exhaustive]` enum; fall back to default arrow for other shapes.
            _ => Self::Default,
        }
    }
}

/// Software-rendered Slint `WindowAdapter` that also captures requested OS mouse cursors.
pub(super) struct SamplerSoftwareWindow {
    window: Window,
    renderer: SoftwareRenderer,
    needs_redraw: Cell<bool>,
    size: Cell<PhysicalSize>,
    cursor: Cell<UiCursor>,
}

impl SamplerSoftwareWindow {
    fn new(repaint_buffer_type: RepaintBufferType) -> Rc<Self> {
        Rc::new_cyclic(|weak: &Weak<Self>| Self {
            window: Window::new(weak.clone()),
            renderer: SoftwareRenderer::new_with_repaint_buffer_type(repaint_buffer_type),
            needs_redraw: Cell::new(false),
            size: Cell::new(PhysicalSize::default()),
            cursor: Cell::new(UiCursor::Default),
        })
    }

    pub(super) fn draw_if_needed(&self, render_callback: impl FnOnce(&SoftwareRenderer)) -> bool {
        if self.needs_redraw.replace(false) {
            render_callback(&self.renderer);
            true
        } else {
            false
        }
    }

    pub(super) fn set_window_size(&self, size: PhysicalSize) {
        self.window.set_size(size);
    }

    pub(super) fn has_active_animations(&self) -> bool {
        self.window.has_active_animations()
    }

    pub(super) fn dispatch_event(&self, event: WindowEvent) {
        self.window.dispatch_event(event);
    }

    #[inline]
    #[must_use]
    pub(super) fn cursor(&self) -> UiCursor {
        self.cursor.get()
    }

    #[inline]
    pub(super) fn set_cursor(&self, cursor: UiCursor) {
        self.cursor.set(cursor);
    }
}

impl WindowAdapter for SamplerSoftwareWindow {
    fn window(&self) -> &Window {
        &self.window
    }

    fn renderer(&self) -> &dyn Renderer {
        &self.renderer
    }

    fn size(&self) -> PhysicalSize {
        self.size.get()
    }

    fn set_size(&self, size: WindowSize) {
        let sf = self.window.scale_factor();
        self.size.set(size.to_physical(sf));
        let logical_size = size.to_logical(sf);
        self.window
            .dispatch_event(WindowEvent::Resized { size: logical_size });
    }

    fn request_redraw(&self) {
        self.needs_redraw.set(true);
    }

    fn internal(&self, _: InternalToken) -> Option<&dyn WindowAdapterInternal> {
        Some(self)
    }
}

impl WindowAdapterInternal for SamplerSoftwareWindow {
    fn set_mouse_cursor(&self, cursor: MouseCursorInner) -> MouseCursorHandling {
        self.cursor.set(UiCursor::from_slint(&cursor));
        MouseCursorHandling::Platform
    }
}

/// Little-endian `0x00RRGGBB` pixel matching the native Win32/X11/macOS blitters.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct XrgbPixel(pub(super) u32);

impl TargetPixel for XrgbPixel {
    #[inline]
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let inv_a = u32::from(u8::MAX - color.alpha);
        let bg_r = (self.0 >> 16) & 0xFF;
        let bg_g = (self.0 >> 8) & 0xFF;
        let bg_b = self.0 & 0xFF;

        let r = (u32::from(color.red) + (bg_r * inv_a + 127) / 255).min(255);
        let g = (u32::from(color.green) + (bg_g * inv_a + 127) / 255).min(255);
        let b = (u32::from(color.blue) + (bg_b * inv_a + 127) / 255).min(255);

        self.0 = (r << 16) | (g << 8) | b;
    }

    #[inline]
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
    }
}

struct SamplerSlintPlatform {
    start: Instant,
}

impl Platform for SamplerSlintPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = SamplerSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        LAST_CREATED_WINDOW.with(|slot| {
            *slot.borrow_mut() = Some(Rc::clone(&window));
        });
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

/// Installs the headless software Slint platform once per UI thread.
pub(super) fn ensure_software_platform() {
    PLATFORM_INSTALLED.with(|installed| {
        if !installed.get() {
            // INTENTIONAL: `set_platform` only returns `SetPlatformError::AlreadySet` if
            // another backend (such as `winit` in the preview binary or another plugin)
            // already registered a platform on this thread. `ViewSurface::new` handles the
            // resulting missing software adapter by returning `None`.
            let _ = slint::platform::set_platform(Box::new(SamplerSlintPlatform {
                start: Instant::now(),
            }));
            installed.set(true);
        }
    });
}

/// Takes the `SamplerSoftwareWindow` created by the most recent `SamplerWindow::new()`.
pub(super) fn take_last_created_window() -> Option<Rc<SamplerSoftwareWindow>> {
    LAST_CREATED_WINDOW.with(|slot| slot.borrow_mut().take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_cursor_indices_are_dense_and_match_all() {
        assert_eq!(UiCursor::ALL.len(), UiCursor::COUNT);
        for (expected, cursor) in UiCursor::ALL.iter().enumerate() {
            assert_eq!(cursor.index(), expected);
        }
    }
}
