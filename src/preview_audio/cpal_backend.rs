//! Native CoreAudio (macOS) and WASAPI (Windows) preview audio backend via `cpal`.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, StreamConfig};

use super::backend::{
    AudioBackend, AudioBackendError, AudioDeviceInfo, RunningStream, format_sample_rate_khz,
};
use super::dsp::{ingest_interleaved_f32, render_interleaved_f32};
use crate::bridge::SharedAudioBridge;
use crate::sampler::SamplerEngine;

const INITIAL_SCRATCH_SAMPLES: usize = 4096;

/// Non-Linux standalone preview audio backend powered by `cpal`.
#[derive(Clone, Copy, Default)]
pub(crate) struct CpalAudioBackend;

fn device_info(device: &Device, is_output: bool) -> Option<AudioDeviceInfo> {
    let id = device.id().ok()?.to_string();
    let name = device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| id.clone());
    let sample_rate_hz = if is_output {
        device.default_output_config().ok().map(|c| c.sample_rate())
    } else {
        device.default_input_config().ok().map(|c| c.sample_rate())
    };
    let detail = sample_rate_hz
        .map(format_sample_rate_khz)
        .unwrap_or_default();
    Some(AudioDeviceInfo {
        id,
        name,
        detail,
        sample_rate_hz,
    })
}

fn find_device(
    host: &cpal::Host,
    device_id: Option<&str>,
    is_output: bool,
) -> Result<Device, AudioBackendError> {
    if let Some(target_id) = device_id {
        let iter = if is_output {
            host.output_devices()
        } else {
            host.input_devices()
        }
        .map_err(|e| AudioBackendError::Unavailable(e.to_string()))?;

        for dev in iter {
            if dev.id().ok().is_some_and(|id| id.to_string() == target_id) {
                return Ok(dev);
            }
        }
        return Err(AudioBackendError::OpenFailed(format!(
            "device not found: {target_id}"
        )));
    }

    let default = if is_output {
        host.default_output_device()
    } else {
        host.default_input_device()
    };
    default.ok_or_else(|| {
        AudioBackendError::Unavailable(String::from(if is_output {
            "no default output device"
        } else {
            "no default input device"
        }))
    })
}

fn build_output_for_format<T>(
    device: &Device,
    config: StreamConfig,
    bridge: Arc<SharedAudioBridge>,
) -> Result<cpal::Stream, AudioBackendError>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels);
    let sr = f64::from(config.sample_rate);
    let mut engine = SamplerEngine::new(sr);
    let mut local_rev = 0;
    let mut scratch = Vec::with_capacity(INITIAL_SCRATCH_SAMPLES);

    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                if scratch.len() < out.len() {
                    scratch.resize(out.len(), 0.0_f32);
                }
                let slice = &mut scratch[..out.len()];
                render_interleaved_f32(&bridge, &mut engine, &mut local_rev, slice, channels);
                for (dst, &src) in out.iter_mut().zip(slice.iter()) {
                    *dst = T::from_sample(src);
                }
            },
            |err| eprintln!("sampler preview output stream error: {err}"),
            None,
        )
        .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))
}

fn build_input_for_format<T>(
    device: &Device,
    config: StreamConfig,
    bridge: Arc<SharedAudioBridge>,
) -> Result<cpal::Stream, AudioBackendError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let mut scratch = Vec::with_capacity(INITIAL_SCRATCH_SAMPLES);

    device
        .build_input_stream(
            config,
            move |input: &[T], _| {
                if scratch.len() < input.len() {
                    scratch.resize(input.len(), 0.0_f32);
                }
                let slice = &mut scratch[..input.len()];
                for (dst, &src) in slice.iter_mut().zip(input.iter()) {
                    *dst = f32::from_sample(src);
                }
                let _ = ingest_interleaved_f32(&bridge, slice, channels);
            },
            |err| eprintln!("sampler preview input stream error: {err}"),
            None,
        )
        .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))
}

impl AudioBackend for CpalAudioBackend {
    fn list_outputs(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let Ok(iter) = host.output_devices() else {
            return Vec::new();
        };
        iter.filter_map(|d| device_info(&d, true)).collect()
    }

    fn list_inputs(&self) -> Vec<AudioDeviceInfo> {
        let host = cpal::default_host();
        let Ok(iter) = host.input_devices() else {
            return Vec::new();
        };
        iter.filter_map(|d| device_info(&d, false)).collect()
    }

    fn start_output(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        let host = cpal::default_host();
        let device = find_device(&host, device_id, true)?;
        let supported = device
            .default_output_config()
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        let sr = supported.sample_rate();
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();

        let stream = match format {
            SampleFormat::F32 => build_output_for_format::<f32>(&device, config, bridge)?,
            SampleFormat::I16 => build_output_for_format::<i16>(&device, config, bridge)?,
            SampleFormat::U16 => build_output_for_format::<u16>(&device, config, bridge)?,
            SampleFormat::I32 => build_output_for_format::<i32>(&device, config, bridge)?,
            SampleFormat::F64 => build_output_for_format::<f64>(&device, config, bridge)?,
            other => {
                return Err(AudioBackendError::OpenFailed(format!(
                    "unsupported sample format {other:?}"
                )));
            }
        };
        stream
            .play()
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        Ok(RunningStream::new(sr, stream))
    }

    fn start_input(
        &self,
        device_id: Option<&str>,
        bridge: Arc<SharedAudioBridge>,
    ) -> Result<RunningStream, AudioBackendError> {
        let host = cpal::default_host();
        let device = find_device(&host, device_id, false)?;
        let supported = device
            .default_input_config()
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        let sr = supported.sample_rate();
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();

        let stream = match format {
            SampleFormat::F32 => build_input_for_format::<f32>(&device, config, bridge)?,
            SampleFormat::I16 => build_input_for_format::<i16>(&device, config, bridge)?,
            SampleFormat::U16 => build_input_for_format::<u16>(&device, config, bridge)?,
            SampleFormat::I32 => build_input_for_format::<i32>(&device, config, bridge)?,
            SampleFormat::F64 => build_input_for_format::<f64>(&device, config, bridge)?,
            other => {
                return Err(AudioBackendError::OpenFailed(format!(
                    "unsupported sample format {other:?}"
                )));
            }
        };
        stream
            .play()
            .map_err(|e| AudioBackendError::OpenFailed(e.to_string()))?;
        Ok(RunningStream::new(sr, stream))
    }
}
