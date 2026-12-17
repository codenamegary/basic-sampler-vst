//! VST3 layered sampler built directly on the VST3 COM ABI with a Slint software UI.

mod bridge;
mod platform;
#[cfg(any(feature = "preview", test))]
mod preview_audio;
mod sampler;
mod ui;
mod vst3;
mod wav;

use std::ffi::c_void;

/// Runs the interactive desktop preview window wired to the sampler UI controller.
///
/// # Errors
///
/// Returns an error if the Slint platform fails to create or run the preview window.
#[cfg(feature = "preview")]
pub fn run_preview() -> Result<(), Box<dyn std::error::Error>> {
    ui::run_preview().map_err(Into::into)
}

/// Renders one headless software frame of the sampler UI into a raw RGBA buffer.
///
/// Returns `None` if the software UI surface cannot be initialized.
#[cfg(feature = "preview")]
#[must_use]
pub fn render_preview_rgba(
    width: i32,
    height: i32,
    ctrl_armed: bool,
) -> Option<(Vec<u8>, u32, u32)> {
    ui::render_preview_rgba(width, height, ctrl_armed)
}

/// Returns the VST3 `IPluginFactory` singleton pointer for the host.
#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> *mut c_void {
    vst3::get_plugin_factory()
}

/// Windows VST3 DLL initialization hook called by hosts on module load.
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub extern "C" fn InitDll() -> bool {
    true
}

/// Windows VST3 DLL teardown hook called by hosts on module unload.
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub extern "C" fn ExitDll() -> bool {
    true
}

/// Linux VST3 module initialization hook.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn ModuleEntry(_shared_library_handle: *mut c_void) -> bool {
    true
}

/// Linux VST3 module teardown hook.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn ModuleExit() -> bool {
    true
}

/// macOS VST3 bundle initialization hook.
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "C" fn bundleEntry(_bundle_ref: *mut c_void) -> bool {
    true
}

/// macOS VST3 bundle teardown hook.
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "C" fn bundleExit() -> bool {
    true
}
