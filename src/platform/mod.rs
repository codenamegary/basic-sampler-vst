//! Platform windowing adapters selected at compile time (`win32`, `x11`, future `macos`).

cfg_select! {
    target_os = "windows" => {
        mod win32;
        pub(crate) use win32::{NativeWindow, is_platform_type_supported};
    }
    target_os = "linux" => {
        mod x11;
        pub(crate) use x11::{NativeWindow, is_platform_type_supported};
    }
    _ => {
        // macOS (`NSView`) backend plugs in here.
        mod stub;
        pub(crate) use stub::{NativeWindow, is_platform_type_supported};
    }
}
