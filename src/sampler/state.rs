//! Binary project and preset state serialization (SMPL v1/v2/v3).

use super::{BuiltInSample, NUM_PADS, PadConfig, PadState};
use crate::wav::SampleBuffer;

const STATE_MAGIC: &[u8; 4] = b"SMPL";
const STATE_VERSION_V1: u32 = 1;
const STATE_VERSION_V2: u32 = 2;
const STATE_VERSION_V3: u32 = 3;

const FLAG_PITCH_TRACK: u8 = 1 << 0;
const FLAG_ONE_SHOT: u8 = 1 << 1;
const FLAG_MUTED: u8 = 1 << 2;
const FLAG_STARTER: u8 = 1 << 3;

pub(crate) struct DecodedPadState {
    pub(crate) name: String,
    pub(crate) file_path: Option<String>,
    pub(crate) built_in: Option<BuiltInSample>,
    pub(crate) config: PadConfig,
    pub(crate) embedded_audio: Option<SampleBuffer>,
}

pub(crate) struct DecodedState {
    pub(crate) master_gain: f64,
    pub(crate) active_preset_name: Option<String>,
    pub(crate) pads: Vec<DecodedPadState>,
}

#[must_use]
pub(crate) fn encode_state(master_gain: f64, pads: &[PadState; NUM_PADS]) -> Vec<u8> {
    encode_state_with_preset(master_gain, pads, None)
}

#[must_use]
pub(crate) fn encode_state_with_preset(
    master_gain: f64,
    pads: &[PadState; NUM_PADS],
    active_preset_name: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(STATE_MAGIC);
    out.extend_from_slice(&STATE_VERSION_V3.to_le_bytes());
    out.extend_from_slice(&master_gain.to_le_bytes());
    write_str(&mut out, active_preset_name.unwrap_or(""));

    for pad in pads {
        write_str(&mut out, &pad.name);
        write_str(&mut out, pad.file_path.as_deref().unwrap_or(""));

        let c = pad.config;
        out.extend_from_slice(&c.low_note.to_le_bytes());
        out.extend_from_slice(&c.high_note.to_le_bytes());
        out.extend_from_slice(&c.root_note.to_le_bytes());
        let flags = (if c.pitch_track { FLAG_PITCH_TRACK } else { 0 })
            | (if c.one_shot { FLAG_ONE_SHOT } else { 0 })
            | (if c.muted { FLAG_MUTED } else { 0 })
            | (if pad.built_in.is_some() {
                FLAG_STARTER
            } else {
                0
            });
        out.push(flags);
        out.push(pad.built_in.map_or(0, BuiltInSample::id));
        out.extend_from_slice(&c.gain.to_le_bytes());
        out.extend_from_slice(&c.pan.to_le_bytes());
        out.extend_from_slice(&c.trim_start.to_le_bytes());
        out.extend_from_slice(&c.trim_end.to_le_bytes());
        out.extend_from_slice(&c.attack_ms.to_le_bytes());
        out.extend_from_slice(&c.decay_ms.to_le_bytes());
        out.extend_from_slice(&c.sustain.to_le_bytes());
        out.extend_from_slice(&c.release_ms.to_le_bytes());

        // Embed compact 16-bit stereo PCM for recorded samples that have no WAV path on disk.
        if pad.is_recorded
            && pad.file_path.is_none()
            && let Some(ref buf) = pad.buffer
            && !buf.is_empty()
        {
            out.push(1);
            out.extend_from_slice(&buf.sample_rate.to_le_bytes());
            let frames = u32::try_from(buf.len()).unwrap_or(0);
            out.extend_from_slice(&frames.to_le_bytes());
            out.reserve(usize::try_from(frames).unwrap_or(0) * 4);
            for (&l, &r) in buf.left.iter().zip(buf.right.iter()) {
                let li = (l.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
                let ri = (r.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
                out.extend_from_slice(&li.to_le_bytes());
                out.extend_from_slice(&ri.to_le_bytes());
            }
        } else {
            out.push(0);
        }
    }

    out
}

#[must_use]
pub(crate) fn decode_state(bytes: &[u8]) -> Option<DecodedState> {
    if bytes.len() < 16 || &bytes[0..4] != STATE_MAGIC {
        return None;
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if !matches!(
        version,
        STATE_VERSION_V1 | STATE_VERSION_V2 | STATE_VERSION_V3
    ) {
        return None;
    }
    let master_gain = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let mut cursor = 16;

    let active_preset_name = if version >= STATE_VERSION_V3 {
        let raw = read_str(bytes, &mut cursor)?;
        (!raw.is_empty()).then_some(raw)
    } else {
        None
    };

    let mut pads = Vec::with_capacity(NUM_PADS);

    for _ in 0..NUM_PADS {
        let name = read_str(bytes, &mut cursor)?;
        let path_str = read_str(bytes, &mut cursor)?;
        let file_path = (!path_str.is_empty()).then_some(path_str);

        let low_note = read_i16(bytes, &mut cursor)?.clamp(0, 127);
        let high_note = read_i16(bytes, &mut cursor)?.clamp(low_note, 127);
        let root_note = read_i16(bytes, &mut cursor)?.clamp(0, 127);
        let flags = *bytes.get(cursor)?;
        cursor += 1;

        let built_in = if version >= STATE_VERSION_V3 {
            let id = *bytes.get(cursor)?;
            cursor += 1;
            BuiltInSample::from_id(id)
        } else if (flags & FLAG_STARTER) != 0 {
            Some(BuiltInSample::WarmKeys)
        } else {
            None
        };

        let config = PadConfig {
            low_note,
            high_note,
            root_note,
            pitch_track: (flags & FLAG_PITCH_TRACK) != 0,
            one_shot: (flags & FLAG_ONE_SHOT) != 0,
            muted: (flags & FLAG_MUTED) != 0,
            gain: read_f32(bytes, &mut cursor)?.clamp(0.0, 1.5),
            pan: read_f32(bytes, &mut cursor)?.clamp(-1.0, 1.0),
            trim_start: read_f32(bytes, &mut cursor)?.clamp(0.0, 0.99),
            trim_end: read_f32(bytes, &mut cursor)?.clamp(0.01, 1.0),
            attack_ms: read_f32(bytes, &mut cursor)?.clamp(0.0, 2000.0),
            decay_ms: read_f32(bytes, &mut cursor)?.clamp(5.0, 3000.0),
            sustain: read_f32(bytes, &mut cursor)?.clamp(0.0, 1.0),
            release_ms: read_f32(bytes, &mut cursor)?.clamp(5.0, 4000.0),
        };

        let mut embedded_audio = None;
        if version >= STATE_VERSION_V2 {
            let has_audio = *bytes.get(cursor)?;
            cursor += 1;
            if has_audio != 0 {
                let sample_rate = read_u32(bytes, &mut cursor)?.max(1);
                let frame_count = usize::try_from(read_u32(bytes, &mut cursor)?).ok()?;
                let byte_len = frame_count.checked_mul(4)?;
                let pcm = bytes.get(cursor..cursor + byte_len)?;
                cursor += byte_len;

                let mut left = Vec::with_capacity(frame_count);
                let mut right = Vec::with_capacity(frame_count);
                for frame in pcm.as_chunks::<4>().0 {
                    let li = i16::from_le_bytes([frame[0], frame[1]]);
                    let ri = i16::from_le_bytes([frame[2], frame[3]]);
                    left.push(f32::from(li) / 32_767.0);
                    right.push(f32::from(ri) / 32_767.0);
                }
                embedded_audio = Some(SampleBuffer::from_stereo(sample_rate, left, right));
            }
        }

        pads.push(DecodedPadState {
            name,
            file_path,
            built_in,
            config,
            embedded_audio,
        });
    }

    Some(DecodedState {
        master_gain,
        active_preset_name,
        pads,
    })
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(*cursor..*cursor + 4)?.try_into().ok()?;
    *cursor += 4;
    Some(u32::from_le_bytes(raw))
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u32::try_from(bytes.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..usize::try_from(len).unwrap_or(0)]);
}

fn read_str(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    let len_bytes: [u8; 4] = bytes.get(*cursor..*cursor + 4)?.try_into().ok()?;
    *cursor += 4;
    let len = usize::try_from(u32::from_le_bytes(len_bytes)).ok()?;
    let slice = bytes.get(*cursor..*cursor + len)?;
    *cursor += len;
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn read_i16(bytes: &[u8], cursor: &mut usize) -> Option<i16> {
    let raw: [u8; 2] = bytes.get(*cursor..*cursor + 2)?.try_into().ok()?;
    *cursor += 2;
    Some(i16::from_le_bytes(raw))
}

fn read_f32(bytes: &[u8], cursor: &mut usize) -> Option<f32> {
    let raw: [u8; 4] = bytes.get(*cursor..*cursor + 4)?.try_into().ok()?;
    *cursor += 4;
    let v = f32::from_le_bytes(raw);
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn constant_buffer(value: f32, frames: usize) -> Arc<SampleBuffer> {
        Arc::new(SampleBuffer::from_stereo(
            48_000,
            vec![value; frames],
            vec![value; frames],
        ))
    }

    #[test]
    fn binary_state_round_trips_all_pads_built_ins_and_preset_name() {
        let mut pads: [PadState; NUM_PADS] = std::array::from_fn(PadState::empty);
        pads[0].name = String::from("Rhodes");
        pads[0].file_path = Some(String::from("C:\\Samples\\Rhodes.wav"));
        pads[0].config.low_note = 40;
        pads[0].config.high_note = 80;
        pads[0].config.root_note = 48;
        pads[0].config.one_shot = true;
        pads[0].config.attack_ms = 25.0;
        pads[0].config.release_ms = 450.0;

        pads[1].name = String::from("Mic 2");
        pads[1].is_recorded = true;
        pads[1].buffer = Some(constant_buffer(0.5, 64));

        pads[2].name = String::from("Kick");
        pads[2].built_in = Some(BuiltInSample::Kick);

        let encoded = encode_state_with_preset(0.65, &pads, Some("Funk Kit"));
        let decoded = decode_state(&encoded).expect("valid state");
        assert!((decoded.master_gain - 0.65).abs() < 1e-9);
        assert_eq!(decoded.active_preset_name.as_deref(), Some("Funk Kit"));
        assert_eq!(decoded.pads.len(), NUM_PADS);
        assert_eq!(decoded.pads[0].name, "Rhodes");
        assert_eq!(
            decoded.pads[0].file_path.as_deref(),
            Some("C:\\Samples\\Rhodes.wav")
        );
        assert_eq!(decoded.pads[0].config, pads[0].config);
        assert!(decoded.pads[0].embedded_audio.is_none());
        assert_eq!(decoded.pads[2].built_in, Some(BuiltInSample::Kick));

        let rec = decoded.pads[1]
            .embedded_audio
            .as_ref()
            .expect("recorded audio embedded");
        assert_eq!(rec.len(), 64);
        assert!((rec.left[0] - 0.5).abs() < 1e-3);
    }
}
