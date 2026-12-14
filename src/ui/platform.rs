//! Per-thread Slint software `Platform` adapter and `0x00RRGGBB` `TargetPixel` type.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::PlatformError;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, WindowAdapter};

thread_local! {
    static PLATFORM_INSTALLED: Cell<bool> = const { Cell::new(false) };
    static LAST_CREATED_WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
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
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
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

/// Takes the `MinimalSoftwareWindow` created by the most recent `SamplerWindow::new()`.
pub(super) fn take_last_created_window() -> Option<Rc<MinimalSoftwareWindow>> {
    LAST_CREATED_WINDOW.with(|slot| slot.borrow_mut().take())
}
