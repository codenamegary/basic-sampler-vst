//! Platform windowing adapters selected at compile time (`win32`, `x11`, `macos`).

#[cfg(all(test, not(target_os = "macos")))]
#[path = "macos/protocol.rs"]
mod macos_protocol_tests;

#[cfg(all(test, not(target_os = "windows")))]
#[path = "win32/protocol.rs"]
mod win32_protocol_tests;

cfg_select! {
    target_os = "windows" => {
        mod win32;
        pub(crate) use win32::{NativeWindow, is_platform_type_supported};
        #[cfg(feature = "preview")]
        pub(crate) use win32::open_url;
    }
    target_os = "linux" => {
        mod x11;
        pub(crate) use x11::{NativeWindow, is_platform_type_supported};
        #[cfg(feature = "preview")]
        pub(crate) use x11::open_url;
    }
    target_os = "macos" => {
        mod macos;
        pub(crate) use macos::{NativeWindow, is_platform_type_supported};
        #[cfg(feature = "preview")]
        pub(crate) use macos::open_url;
    }
    _ => {
        mod stub;
        pub(crate) use stub::{NativeWindow, is_platform_type_supported};
        #[cfg(feature = "preview")]
        pub(crate) use stub::open_url;
    }
}
