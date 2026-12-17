//! Dynamic `libpulse-simple.so.0` audio backend and `pactl` device discovery for Linux.

use std::ffi::c_int;
#[cfg(feature = "preview")]
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{align_of, size_of};
#[cfg(feature = "preview")]
use std::process::Command;
#[cfg(feature = "preview")]
use std::ptr;
#[cfg(feature = "preview")]
use std::sync::atomic::Ordering;
#[cfg(feature = "preview")]
use std::sync::{Arc, OnceLock};

#[cfg(feature = "preview")]
use super::backend::{
    AudioBackend, AudioBackendError, DEFAULT_PREVIEW_SAMPLE_RATE, RunningStream, ThreadStreamGuard,
};
use super::backend::{AudioDeviceInfo, format_sample_rate_khz};
#[cfg(feature = "preview")]
use super::dsp::{ingest_interleaved_f32, render_interleaved_f32};
#[cfg(feature = "preview")]
use crate::bridge::SharedAudioBridge;
#[cfg(feature = "preview")]
use crate::sampler::SamplerEngine;

#[cfg(feature = "preview")]
const RTLD_LAZY: c_int = 1;
#[cfg(feature = "preview")]
const RTLD_LOCAL: c_int = 0;

#[cfg(feature = "preview")]
const PA_STREAM_PLAYBACK: c_int = 1;
#[cfg(feature = "preview")]
const PA_STREAM_RECORD: c_int = 2;
#[cfg(feature = "preview")]
const PA_SAMPLE_FLOAT32LE: c_int = 5;

#[cfg(feature = "preview")]
const BLOCK_FRAMES_U32: u32 = 256;
#[cfg(feature = "preview")]
const BLOCK_FRAMES: usize = BLOCK_FRAMES_U32 as usize;
#[cfg(feature = "preview")]
const STEREO_CHANNELS_U8: u8 = 2;
#[cfg(feature = "preview")]
const STEREO_CHANNELS: usize = STEREO_CHANNELS_U8 as usize;
#[cfg(feature = "preview")]
const BYTES_PER_STEREO_FRAME: u32 = (STEREO_CHANNELS_U8 as u32) * 4;
#[cfg(feature = "preview")]
const _: () = assert!(size_of::<f32>() == 4);

#[cfg(feature = "preview")]
#[repr(C)]
struct PaSimple {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

const _: () = {
    assert!(size_of::<PaSampleSpec>() == 12);
    assert!(align_of::<PaSampleSpec>() == 4);
    assert!(size_of::<PaBufferAttr>() == 20);
    assert!(align_of::<PaBufferAttr>() == 4);
};

#[cfg(feature = "preview")]
unsafe extern "C" {
    unsafe fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    unsafe fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[cfg(feature = "preview")]
type PaSimpleNewFn = unsafe extern "C" fn(
    server: *const c_char,
    name: *const c_char,
    dir: c_int,
    dev: *const c_char,
    stream_name: *const c_char,
    ss: *const PaSampleSpec,
    map: *const c_void,
    attr: *const PaBufferAttr,
    error: *mut c_int,
) -> *mut PaSimple;
#[cfg(feature = "preview")]
type PaSimpleWriteFn = unsafe extern "C" fn(
    s: *mut PaSimple,
    data: *const c_void,
    bytes: usize,
    error: *mut c_int,
) -> c_int;
#[cfg(feature = "preview")]
type PaSimpleReadFn = unsafe extern "C" fn(
    s: *mut PaSimple,
    data: *mut c_void,
    bytes: usize,
    error: *mut c_int,
) -> c_int;
#[cfg(feature = "preview")]
type PaSimpleFlushFn = unsafe extern "C" fn(s: *mut PaSimple, error: *mut c_int) -> c_int;
#[cfg(feature = "preview")]
type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut PaSimple);

#[cfg(feature = "preview")]
struct PulseSimpleLib {
    simple_new: PaSimpleNewFn,
    simple_write: PaSimpleWriteFn,
    simple_read: PaSimpleReadFn,
    simple_flush: PaSimpleFlushFn,
    simple_free: PaSimpleFreeFn,
}

#[cfg(feature = "preview")]
static PULSE_LIB: OnceLock<Option<PulseSimpleLib>> = OnceLock::new();

#[cfg(feature = "preview")]
fn pulse_lib() -> Option<&'static PulseSimpleLib> {
    PULSE_LIB.get_or_init(load_pulse_simple).as_ref()
}

#[cfg(feature = "preview")]
fn load_pulse_simple() -> Option<PulseSimpleLib> {
    let candidates = [c"libpulse-simple.so.0", c"libpulse-simple.so"];
    let mut handle = ptr::null_mut();
    for lib_name in candidates {
        // SAFETY: `lib_name` is a static null-terminated C string; `dlopen` is thread-safe.
        handle = unsafe { dlopen(lib_name.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if !handle.is_null() {
            break;
        }
    }
    if handle.is_null() {
        return None;
    }

    // SAFETY: Each symbol is resolved from `libpulse-simple.so.0` with its documented C ABI signature.
    unsafe {
        Some(PulseSimpleLib {
            simple_new: load_sym(handle, c"pa_simple_new")?,
            simple_write: load_sym(handle, c"pa_simple_write")?,
            simple_read: load_sym(handle, c"pa_simple_read")?,
            simple_flush: load_sym(handle, c"pa_simple_flush")?,
            simple_free: load_sym(handle, c"pa_simple_free")?,
        })
    }
}

/// # Safety
/// `handle` must be a valid `dlopen` handle and `T` must match the C ABI function pointer type of `symbol`.
#[cfg(feature = "preview")]
unsafe fn load_sym<T: Copy>(handle: *mut c_void, symbol: &CStr) -> Option<T> {
    // SAFETY: Caller guarantees `handle` is valid and `symbol` is null-terminated.
    let ptr = unsafe { dlsym(handle, symbol.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    debug_assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
    // SAFETY: Function pointer `T` has identical layout to `*mut c_void` on Linux targets.
    Some(unsafe { std::mem::transmute_copy(&ptr) })
}

#[cfg(feature = "preview")]
struct PaHandle {
    raw: *mut PaSimple,
    lib: &'static PulseSimpleLib,
}

// SAFETY: `pa_simple` handles are owned exclusively by a single audio thread after creation
// and freed on that same thread before exit.
#[cfg(feature = "preview")]
unsafe impl Send for PaHandle {}

#[cfg(feature = "preview")]
impl PaHandle {
    fn open(
        dir: c_int,
        device_id: Option<&str>,
        stream_name: &CStr,
        sample_rate_hz: u32,
    ) -> Result<Self, AudioBackendError> {
        let lib = pulse_lib().ok_or_else(|| {
            AudioBackendError::Unavailable(String::from("libpulse-simple.so.0 not found"))
        })?;
        let dev_cstr =
            match device_id {
                Some(id) => Some(CString::new(id).map_err(|_| {
                    AudioBackendError::OpenFailed(String::from("invalid device id"))
                })?),
                None => None,
            };
        let ss = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32LE,
            rate: sample_rate_hz,
            channels: STEREO_CHANNELS_U8,
        };
        let target_bytes = BLOCK_FRAMES_U32 * BYTES_PER_STEREO_FRAME * 2;
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: if dir == PA_STREAM_PLAYBACK {
                target_bytes
            } else {
                u32::MAX
            },
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: if dir == PA_STREAM_RECORD {
                target_bytes
            } else {
                u32::MAX
            },
        };
        let mut err: c_int = 0;
        let dev_ptr = dev_cstr.as_ref().map_or(ptr::null(), |c| c.as_ptr());
        // SAFETY: All pointers are either valid for the call or null as allowed by `pa_simple_new`.
        let raw = unsafe {
            (lib.simple_new)(
                ptr::null(),
                c"Sampler Preview".as_ptr(),
                dir,
                dev_ptr,
                stream_name.as_ptr(),
                &ss,
                ptr::null(),
                &attr,
                &mut err,
            )
        };
        if raw.is_null() {
            return Err(AudioBackendError::OpenFailed(format!(
                "pulseaudio error {err}"
            )));
        }
        Ok(Self { raw, lib })
    }

    fn write_f32(&mut self, samples: &[f32]) -> Result<(), c_int> {
        let mut err: c_int = 0;
        let bytes = std::mem::size_of_val(samples);
        // SAFETY: `self.raw` is live and `samples` is readable for `bytes`.
        let rc =
            unsafe { (self.lib.simple_write)(self.raw, samples.as_ptr().cast(), bytes, &mut err) };
        if rc < 0 { Err(err) } else { Ok(()) }
    }

    fn read_f32(&mut self, samples: &mut [f32]) -> Result<(), c_int> {
        let mut err: c_int = 0;
        let bytes = std::mem::size_of_val(samples);
        // SAFETY: `self.raw` is live and `samples` is writable for `bytes`.
        let rc = unsafe {
            (self.lib.simple_read)(self.raw, samples.as_mut_ptr().cast(), bytes, &mut err)
        };
        if rc < 0 { Err(err) } else { Ok(()) }
    }

    fn flush(&mut self) {
        let mut err: c_int = 0;
        // SAFETY: `self.raw` is a live `pa_simple` handle.
        unsafe {
            // Intentional: flush is best-effort during stream teardown before `pa_simple_free`.
            let _ = (self.lib.simple_flush)(self.raw, &mut err);
        }
    }
}

#[cfg(feature = "preview")]
impl Drop for PaHandle {
    fn drop(&mut self) {
        self.flush();
        // SAFETY: `self.raw` is non-null and freed exactly once here.
        unsafe {
            (self.lib.simple_free)(self.raw);
        }
    }
}

/// Parses `pactl list sinks` or `pactl list sources` output into device entries.
fn parse_pactl_devices(text: &str) -> Vec<AudioDeviceInfo> {
    let mut devices = Vec::new();
    let mut current_id: Option<String> = None;
    let mut current_desc: Option<String> = None;
    let mut current_rate: Option<u32> = None;

    let flush = |devices: &mut Vec<AudioDeviceInfo>,
                 id: &mut Option<String>,
                 desc: &mut Option<String>,
                 rate: &mut Option<u32>| {
        if let Some(dev_id) = id.take() {
            let name = desc
                .take()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| dev_id.clone());
            let sr = rate.take();
            let detail = sr.map(format_sample_rate_khz).unwrap_or_default();
            devices.push(AudioDeviceInfo {
                id: dev_id,
                name,
                detail,
                sample_rate_hz: sr,
            });
        } else {
            *desc = None;
            *rate = None;
        }
    };

    for line in text.lines() {
        let is_header = !line.starts_with(['\t', ' '])
            && (line.starts_with("Sink #") || line.starts_with("Source #"));
        if is_header {
            flush(
                &mut devices,
                &mut current_id,
                &mut current_desc,
                &mut current_rate,
            );
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("Name:") {
            let val = rest.trim();
            if !val.is_empty() && current_id.is_none() {
                current_id = Some(val.to_owned());
            }
        } else if let Some(rest) = trimmed.strip_prefix("Description:") {
            let val = rest.trim();
            if !val.is_empty() && current_desc.is_none() {
                current_desc = Some(val.to_owned());
            }
        } else if let Some(rest) = trimmed.strip_prefix("Sample Specification:") {
            current_rate = parse_sample_spec_rate(rest);
        }
    }
    flush(
        &mut devices,
        &mut current_id,
        &mut current_desc,
        &mut current_rate,
    );
    devices
}

fn parse_sample_spec_rate(spec: &str) -> Option<u32> {
    for token in spec.split_whitespace() {
        if let Some(hz) = token.strip_suffix("Hz")
            && let Ok(rate) = hz.parse::<u32>()
            && rate > 0
        {
            return Some(rate);
        }
    }
    None
}

#[cfg(feature = "preview")]
fn query_pactl_devices(kind: &str) -> Vec<AudioDeviceInfo> {
    let Ok(output) = Command::new("pactl").args(["list", kind]).output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_pactl_devices(&text)
}

/// Linux standalone preview audio backend backed by PulseAudio (`libpulse-simple.so.0`).
#[cfg(feature = "preview")]
#[derive(Clone, Copy, Default)]
pub(crate) struct PulseAudioBackend;

#[cfg(feature = "preview")]
impl AudioBackend for PulseAudioBackend {
    fn list_outputs(&self) -> Vec<AudioDeviceInfo> {
        query_pactl_devices("sinks")
    }

    fn list_inputs(&self) -> Vec<AudioDeviceInfo> {
        query_pactl_devices("sources")
    }

    fn start_output(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        let sr = DEFAULT_PREVIEW_SAMPLE_RATE;
        let mut handle = PaHandle::open(PA_STREAM_PLAYBACK, device_id, c"Playback", sr)?;
        let guard = ThreadStreamGuard::spawn("sampler-pa-out", move |stop| {
            let mut engine = SamplerEngine::new(f64::from(sr));
            let mut local_rev = 0;
            let mut buf = vec![0.0_f32; BLOCK_FRAMES * STEREO_CHANNELS];

            while !stop.load(Ordering::Acquire) {
                render_interleaved_f32(
                    &bridge,
                    &mut engine,
                    &mut local_rev,
                    &mut buf,
                    STEREO_CHANNELS,
                );
                if handle.write_f32(&buf).is_err() {
                    break;
                }
            }
            drop(handle);
        })?;
        Ok(RunningStream::new(sr, guard))
    }

    fn start_input(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        let sr = DEFAULT_PREVIEW_SAMPLE_RATE;
        let mut handle = PaHandle::open(PA_STREAM_RECORD, device_id, c"Sidechain", sr)?;
        let guard = ThreadStreamGuard::spawn_detached("sampler-pa-in", move |stop| {
            let mut buf = vec![0.0_f32; BLOCK_FRAMES * STEREO_CHANNELS];

            while !stop.load(Ordering::Acquire) {
                if handle.read_f32(&mut buf).is_err() || stop.load(Ordering::Acquire) {
                    break;
                }
                let _ = ingest_interleaved_f32(&bridge, &buf, STEREO_CHANNELS);
            }
            drop(handle);
        })?;
        Ok(RunningStream::new(sr, guard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pactl_list_sources_into_device_names_descriptions_and_rates() {
        let sample = "\
Source #1
\tState: SUSPENDED
\tName: RDPSink.monitor
\tDescription: Monitor of RDP Sink
\tSample Specification: s16le 2ch 44100Hz
\tChannel Map: front-left,front-right

Source #2
\tState: RUNNING
\tName: alsa_input.usb-Focusrite
\tDescription: Scarlett 2i2 Analog Stereo
\tSample Specification: float32le 2ch 48000Hz

Source #3
\tName: unnamed_virtual_source
";

        let devices = parse_pactl_devices(sample);
        assert_eq!(devices.len(), 3);

        assert_eq!(devices[0].id, "RDPSink.monitor");
        assert_eq!(devices[0].name, "Monitor of RDP Sink");
        assert_eq!(devices[0].sample_rate_hz, Some(44_100));
        assert_eq!(devices[0].detail, format_sample_rate_khz(44_100));

        assert_eq!(devices[1].id, "alsa_input.usb-Focusrite");
        assert_eq!(devices[1].name, "Scarlett 2i2 Analog Stereo");
        assert_eq!(devices[1].sample_rate_hz, Some(48_000));
        assert_eq!(devices[1].detail, "48.0 kHz");

        assert_eq!(devices[2].id, "unnamed_virtual_source");
        assert_eq!(devices[2].name, "unnamed_virtual_source");
        assert_eq!(devices[2].sample_rate_hz, None);
    }
}
