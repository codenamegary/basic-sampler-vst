//! Zero-dependency WAV decoder supporting PCM (8/16/24/32-bit), IEEE float (32/64-bit),
//! and `WAVE_FORMAT_EXTENSIBLE` mono/stereo files.

use std::fmt;
use std::fs;
use std::path::Path;

pub(crate) const WAVEFORM_BINS: usize = 512;

const FORMAT_PCM: u16 = 1;
const FORMAT_IEEE_FLOAT: u16 = 3;
const FORMAT_EXTENSIBLE: u16 = 0xFFFE;

// KSDATAFORMAT_SUBTYPE_PCM: 00000001-0000-0010-8000-00aa00389b71
const SUBFORMAT_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: 00000003-0000-0010-8000-00aa00389b71
const SUBFORMAT_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

#[derive(Debug)]
pub(crate) enum WavError {
    Io(std::io::Error),
    InvalidHeader,
    MissingChunk(&'static str),
    UnsupportedFormat(u16, u16),
    EmptyAudio,
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "i/o error: {err}"),
            Self::InvalidHeader => f.write_str("invalid riff/wave header"),
            Self::MissingChunk(name) => write!(f, "missing {name} chunk"),
            Self::UnsupportedFormat(tag, bits) => {
                write!(f, "unsupported wav format {tag} ({bits}-bit)")
            }
            Self::EmptyAudio => f.write_str("wav contains zero audio frames"),
        }
    }
}

impl From<std::io::Error> for WavError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Decoded stereo audio buffer with precomputed waveform overview peaks.
pub(crate) struct SampleBuffer {
    pub(crate) sample_rate: u32,
    pub(crate) left: Box<[f32]>,
    pub(crate) right: Box<[f32]>,
    #[cfg_attr(
        not(any(target_os = "windows", target_os = "linux", target_os = "macos", test)),
        expect(
            dead_code,
            reason = "read by waveform renderer in native window backends"
        )
    )]
    pub(crate) peaks: Box<[(f32, f32)]>,
}

impl SampleBuffer {
    #[must_use]
    pub(crate) fn from_stereo(sample_rate: u32, left: Vec<f32>, right: Vec<f32>) -> Self {
        let len = left.len().min(right.len());
        let left_box = left[..len].to_vec().into_boxed_slice();
        let right_box = right[..len].to_vec().into_boxed_slice();
        let peaks = compute_peaks(&left_box, &right_box);
        Self {
            sample_rate: sample_rate.max(1),
            left: left_box,
            right: right_box,
            peaks,
        }
    }

    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.left.len()
    }

    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.left.is_empty()
    }
}

fn compute_peaks(left: &[f32], right: &[f32]) -> Box<[(f32, f32)]> {
    if left.is_empty() {
        return vec![(0.0, 0.0); WAVEFORM_BINS].into_boxed_slice();
    }
    let mut peaks = Vec::with_capacity(WAVEFORM_BINS);
    let total = left.len();
    for bin in 0..WAVEFORM_BINS {
        let start = (bin * total) / WAVEFORM_BINS;
        let end = (((bin + 1) * total) / WAVEFORM_BINS)
            .max(start + 1)
            .min(total);
        let mut min_v = 1.0_f32;
        let mut max_v = -1.0_f32;
        for i in start..end {
            let v = 0.5 * (left[i] + right[i]);
            if v < min_v {
                min_v = v;
            }
            if v > max_v {
                max_v = v;
            }
        }
        peaks.push((min_v.clamp(-1.0, 1.0), max_v.clamp(-1.0, 1.0)));
    }
    peaks.into_boxed_slice()
}

pub(crate) fn load_wav_file(path: &Path) -> Result<SampleBuffer, WavError> {
    let bytes = fs::read(path)?;
    decode_wav_bytes(&bytes)
}

#[derive(Clone, Copy)]
enum SampleEncoding {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
    Float64,
}

#[derive(Clone, Copy)]
struct FmtChunk {
    encoding: SampleEncoding,
    channels: usize,
    sample_rate: u32,
    bytes_per_sample: usize,
}

pub(crate) fn decode_wav_bytes(bytes: &[u8]) -> Result<SampleBuffer, WavError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::InvalidHeader);
    }

    let mut fmt: Option<FmtChunk> = None;
    let mut data_slice: Option<&[u8]> = None;

    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = usize::try_from(read_u32_le(bytes, pos + 4)).unwrap_or(0);
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(chunk_size).min(bytes.len());
        let chunk_data = &bytes[data_start..data_end];

        if chunk_id == b"fmt " {
            fmt = Some(parse_fmt_chunk(chunk_data)?);
        } else if chunk_id == b"data" {
            data_slice = Some(chunk_data);
        }

        // RIFF chunks are padded to even byte boundaries.
        let padded = chunk_size + (chunk_size & 1);
        pos = data_start.saturating_add(padded);
    }

    let fmt = fmt.ok_or(WavError::MissingChunk("fmt"))?;
    let data = data_slice.ok_or(WavError::MissingChunk("data"))?;

    let frame_bytes = fmt.channels.saturating_mul(fmt.bytes_per_sample);
    if frame_bytes == 0 {
        return Err(WavError::InvalidHeader);
    }
    let frame_count = data.len() / frame_bytes;
    if frame_count == 0 {
        return Err(WavError::EmptyAudio);
    }

    let mut left = Vec::with_capacity(frame_count);
    let mut right = Vec::with_capacity(frame_count);

    for frame_idx in 0..frame_count {
        let base = frame_idx * frame_bytes;
        let s0 = decode_sample(data, base, fmt.encoding);
        let s1 = if fmt.channels >= 2 {
            decode_sample(data, base + fmt.bytes_per_sample, fmt.encoding)
        } else {
            s0
        };
        left.push(s0);
        right.push(s1);
    }

    Ok(SampleBuffer::from_stereo(fmt.sample_rate, left, right))
}

fn parse_fmt_chunk(chunk: &[u8]) -> Result<FmtChunk, WavError> {
    if chunk.len() < 16 {
        return Err(WavError::InvalidHeader);
    }
    let mut format_tag = read_u16_le(chunk, 0);
    let channels = usize::from(read_u16_le(chunk, 2));
    let sample_rate = read_u32_le(chunk, 4);
    let bits_per_sample = read_u16_le(chunk, 14);

    if channels == 0 || sample_rate == 0 {
        return Err(WavError::InvalidHeader);
    }

    if format_tag == FORMAT_EXTENSIBLE {
        if chunk.len() < 40 {
            return Err(WavError::InvalidHeader);
        }
        let subformat = &chunk[24..40];
        if subformat == SUBFORMAT_PCM {
            format_tag = FORMAT_PCM;
        } else if subformat == SUBFORMAT_IEEE_FLOAT {
            format_tag = FORMAT_IEEE_FLOAT;
        } else {
            return Err(WavError::UnsupportedFormat(format_tag, bits_per_sample));
        }
    }

    let (encoding, bytes_per_sample) = match (format_tag, bits_per_sample) {
        (FORMAT_PCM, 8) => (SampleEncoding::Pcm8, 1),
        (FORMAT_PCM, 16) => (SampleEncoding::Pcm16, 2),
        (FORMAT_PCM, 24) => (SampleEncoding::Pcm24, 3),
        (FORMAT_PCM, 32) => (SampleEncoding::Pcm32, 4),
        (FORMAT_IEEE_FLOAT, 32) => (SampleEncoding::Float32, 4),
        (FORMAT_IEEE_FLOAT, 64) => (SampleEncoding::Float64, 8),
        _ => return Err(WavError::UnsupportedFormat(format_tag, bits_per_sample)),
    };

    Ok(FmtChunk {
        encoding,
        channels,
        sample_rate,
        bytes_per_sample,
    })
}

#[inline]
fn decode_sample(data: &[u8], offset: usize, encoding: SampleEncoding) -> f32 {
    match encoding {
        SampleEncoding::Pcm8 => (f32::from(data[offset]) - 128.0) / 128.0,
        SampleEncoding::Pcm16 => {
            let v = i16::from_le_bytes([data[offset], data[offset + 1]]);
            f32::from(v) / 32_768.0
        }
        SampleEncoding::Pcm24 => {
            let b0 = i32::from(data[offset]);
            let b1 = i32::from(data[offset + 1]) << 8;
            let b2 = i32::from(data[offset + 2]) << 16;
            // Sign-extend 24-bit little-endian integer.
            let signed = ((b0 | b1 | b2) << 8) >> 8;
            (signed as f32) / 8_388_608.0
        }
        SampleEncoding::Pcm32 => {
            let v = i32::from_le_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]);
            (v as f32) / 2_147_483_648.0
        }
        SampleEncoding::Float32 => f32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]),
        SampleEncoding::Float64 => f64::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]) as f32,
    }
}

#[inline]
fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

#[inline]
fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_wav(
        format_tag: u16,
        channels: u16,
        sample_rate: u32,
        bits: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let block_align = channels * (bits / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let riff_size = u32::try_from(36 + payload.len()).expect("test wav fits in u32");

        let mut out = Vec::with_capacity(44 + payload.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format_tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&u32::try_from(payload.len()).expect("len").to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn decodes_16bit_mono_pcm_to_stereo() {
        let mut payload = Vec::new();
        for sample in [0i16, 16_384, -16_384, 32_767] {
            payload.extend_from_slice(&sample.to_le_bytes());
        }
        let wav = build_wav(FORMAT_PCM, 1, 48_000, 16, &payload);
        let buf = decode_wav_bytes(&wav).expect("valid 16-bit wav");
        assert_eq!(buf.sample_rate, 48_000);
        assert_eq!(buf.len(), 4);
        assert!((buf.left[1] - 0.5).abs() < 1e-4);
        assert!((buf.right[2] + 0.5).abs() < 1e-4);
        assert_eq!(buf.peaks.len(), WAVEFORM_BINS);
    }

    #[test]
    fn decodes_24bit_stereo_pcm() {
        // +0.5 in 24-bit = 0x400000, -0.5 = 0xC00000
        let payload = [0x00, 0x00, 0x40, 0x00, 0x00, 0xC0];
        let wav = build_wav(FORMAT_PCM, 2, 44_100, 24, &payload);
        let buf = decode_wav_bytes(&wav).expect("valid 24-bit wav");
        assert_eq!(buf.len(), 1);
        assert!((buf.left[0] - 0.5).abs() < 1e-5);
        assert!((buf.right[0] + 0.5).abs() < 1e-5);
    }

    #[test]
    fn decodes_32bit_float_stereo() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&0.25_f32.to_le_bytes());
        payload.extend_from_slice(&(-0.75_f32).to_le_bytes());
        let wav = build_wav(FORMAT_IEEE_FLOAT, 2, 96_000, 32, &payload);
        let buf = decode_wav_bytes(&wav).expect("valid 32-bit float wav");
        assert_eq!(buf.sample_rate, 96_000);
        assert!((buf.left[0] - 0.25).abs() < 1e-6);
        assert!((buf.right[0] + 0.75).abs() < 1e-6);
    }
}
