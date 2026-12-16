//! Stub window backend for targets without a native GUI implementation yet.

use std::ffi::c_void;
use std::sync::Arc;

use crate::bridge::SharedAudioBridge;

pub(crate) struct NativeWindow;

#[must_use]
pub(crate) fn is_platform_type_supported(_platform_type: &[u8]) -> bool {
    false
}

/// No-op URL opener for targets without a native GUI implementation.
#[cfg(feature = "preview")]
pub(crate) fn open_url(_url: &str) {}

impl NativeWindow {
    pub(crate) fn create(
        _parent: *mut c_void,
        _frame: *mut c_void,
        _width: i32,
        _height: i32,
        _bridge: Arc<SharedAudioBridge>,
    ) -> Option<Self> {
        None
    }

    pub(crate) fn resize(&mut self, _width: i32, _height: i32) {}

    #[must_use]
    pub(crate) fn is_text_input_active(&self) -> bool {
        false
    }

    pub(crate) fn on_key_pressed(&mut self, _text: &str) -> bool {
        false
    }

    pub(crate) fn on_key_released(&mut self, _text: &str) -> bool {
        false
    }

    pub(crate) fn on_focus_lost(&mut self) {}

    pub(crate) fn destroy(&mut self) {}
}
