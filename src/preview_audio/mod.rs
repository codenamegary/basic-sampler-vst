//! Standalone preview audio bridge, device management, and built-in test sidechain source.

mod backend;
#[cfg(all(feature = "preview", not(target_os = "linux")))]
mod cpal_backend;
mod dsp;
mod host;
#[cfg(target_os = "linux")]
mod pulse;
#[cfg(test)]
mod tests;

pub(crate) use backend::AudioBackend;
#[cfg(test)]
pub(crate) use backend::{AudioBackendError, AudioDeviceInfo, RunningStream};
pub(crate) use host::{AudioMenuOption, PreviewAudioHost};

#[cfg(feature = "preview")]
cfg_select! {
    target_os = "linux" => {
        pub(crate) type PlatformAudioBackend = pulse::PulseAudioBackend;

        #[must_use]
        pub(crate) fn platform_backend() -> PlatformAudioBackend {
            pulse::PulseAudioBackend
        }
    }
    _ => {
        pub(crate) type PlatformAudioBackend = cpal_backend::CpalAudioBackend;

        #[must_use]
        pub(crate) fn platform_backend() -> PlatformAudioBackend {
            cpal_backend::CpalAudioBackend
        }
    }
}
