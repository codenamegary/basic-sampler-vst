//! Platform audio backend seam, device descriptors, error types, and stream lifetime guards.

use std::any::Any;
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::bridge::SharedAudioBridge;

pub(super) const DEFAULT_PREVIEW_SAMPLE_RATE: u32 = 44_100;

/// Hardware or virtual audio endpoint discovered by a platform backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioDeviceInfo {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) sample_rate_hz: Option<u32>,
}

/// Recoverable error returned when opening a standalone preview audio stream fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AudioBackendError {
    Unavailable(String),
    OpenFailed(String),
}

impl fmt::Display for AudioBackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) => write!(f, "audio backend unavailable: {msg}"),
            Self::OpenFailed(msg) => write!(f, "failed to open audio stream: {msg}"),
        }
    }
}

impl Error for AudioBackendError {}

/// Live stream guard whose `Drop` stops the underlying audio callback or worker thread.
pub(crate) struct RunningStream {
    pub(crate) sample_rate_hz: u32,
    _guard: Box<dyn Any>,
}

impl RunningStream {
    #[must_use]
    pub(crate) fn new(sample_rate_hz: u32, guard: impl Any + 'static) -> Self {
        Self {
            sample_rate_hz: sample_rate_hz.max(1),
            _guard: Box::new(guard),
        }
    }
}

/// Stoppable background worker thread guard for streams driven by a blocking loop.
pub(super) struct ThreadStreamGuard {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl ThreadStreamGuard {
    pub(super) fn spawn(
        name: &str,
        f: impl FnOnce(Arc<AtomicBool>) + Send + 'static,
    ) -> Result<Self, AudioBackendError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let join = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || f(stop_worker))
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        Ok(Self {
            stop,
            join: Some(join),
        })
    }

    /// Spawns a worker whose blocking read may outlive drop (e.g. a suspended PulseAudio source).
    /// Dropping signals `stop` immediately without blocking the UI thread in `join()`.
    #[cfg(any(all(feature = "preview", target_os = "linux"), test))]
    pub(super) fn spawn_detached(
        name: &str,
        f: impl FnOnce(Arc<AtomicBool>) + Send + 'static,
    ) -> Result<Self, AudioBackendError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let _ = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || f(stop_worker))
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        Ok(Self { stop, join: None })
    }
}

impl Drop for ThreadStreamGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.join.take() {
            // Intentional: Drop cannot propagate worker panics and the stream is already tearing down.
            let _ = handle.join();
        }
    }
}

/// Platform audio seam for enumerating and opening standalone preview streams.
pub(crate) trait AudioBackend {
    fn list_outputs(&self) -> Vec<AudioDeviceInfo>;
    fn list_inputs(&self) -> Vec<AudioDeviceInfo>;
    fn start_output(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError>;
    fn start_input(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError>;
}

#[must_use]
pub(super) fn format_sample_rate_khz(sr: u32) -> String {
    format!("{:.1} kHz", f64::from(sr) / 1000.0)
}
