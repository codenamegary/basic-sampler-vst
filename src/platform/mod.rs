//! Platform windowing adapters selected at compile time (`win32`, future `x11` / `macos`).

cfg_select! {
    target_os = "windows" => {
        mod win32;
        pub(crate) use win32::{NativeWindow, is_platform_type_supported};
    }
    _ => {
        // Linux (`X11EmbedWindowID` + VST3 `IRunLoop`) and macOS (`NSView`) backends plug in here.
        mod stub;
        pub(crate) use stub::{NativeWindow, is_platform_type_supported};
    }
}
