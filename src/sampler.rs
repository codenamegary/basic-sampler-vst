//! 8-pad polyphonic layered sampler DSP engine, built-in starter sample, and binary state codec.

use std::f64::consts::{FRAC_PI_4, TAU};
use std::sync::Arc;

use crate::wav::SampleBuffer;

pub(crate) const NUM_PADS: usize = 8;
pub(crate) const MAX_VOICES: usize = 32;
pub(crate) const DEFAULT_SAMPLE_RATE: f64 = 44_100.0;

const STATE_MAGIC: &[u8; 4] = b"SMPL";
const STATE_VERSION_V1: u32 = 1;
const STATE_VERSION_V2: u32 = 2;
const MIN_RAMP_MS: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PadConfig {
    pub(crate) low_note: i16,
    pub(crate) high_note: i16,
    pub(crate) root_note: i16,
    pub(crate) pitch_track: bool,
    pub(crate) one_shot: bool,
    pub(crate) muted: bool,
    pub(crate) gain: f32,
    pub(crate) pan: f32,
    pub(crate) trim_start: f32,
    pub(crate) trim_end: f32,
    pub(crate) attack_ms: f32,
    pub(crate) decay_ms: f32,
    pub(crate) sustain: f32,
    pub(crate) release_ms: f32,
}

impl Default for PadConfig {
    fn default() -> Self {
        Self {
            low_note: 36,  // C2
            high_note: 72, // C5
            root_note: 48, // C3
            pitch_track: true,
            one_shot: false,
            muted: false,
            gain: 0.85,
            pan: 0.0,
            trim_start: 0.0,
            trim_end: 1.0,
            attack_ms: 5.0,
            decay_ms: 180.0,
            sustain: 0.75,
            release_ms: 220.0,
        }
    }
}

#[derive(Clone)]
pub(crate) struct PadState {
    pub(crate) name: String,
    pub(crate) file_path: Option<String>,
    pub(crate) is_recorded: bool,
    pub(crate) config: PadConfig,
    pub(crate) buffer: Option<Arc<SampleBuffer>>,
}

impl PadState {
    #[must_use]
    pub(crate) fn empty(index: usize) -> Self {
        Self {
            name: format!("Pad {}", index + 1),
            file_path: None,
            is_recorded: false,
            config: PadConfig::default(),
            buffer: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

struct Voice {
    stage: EnvStage,
    pad_idx: usize,
    channel: i16,
    pitch: i16,
    note_id: i32,
    direct_audition: bool,
    one_shot: bool,
    buffer: Option<Arc<SampleBuffer>>,
    pos: f64,
    end_pos: f64,
    rate: f64,
    velocity: f64,
    gain_l: f64,
    gain_r: f64,
    env: f64,
    attack_step: f64,
    decay_step: f64,
    sustain_level: f64,
    release_step: f64,
    age: u64,
}

impl Voice {
    fn idle() -> Self {
        Self {
            stage: EnvStage::Idle,
            pad_idx: 0,
            channel: 0,
            pitch: 0,
            note_id: -1,
            direct_audition: false,
            one_shot: false,
            buffer: None,
            pos: 0.0,
            end_pos: 0.0,
            rate: 1.0,
            velocity: 0.0,
            gain_l: 0.0,
            gain_r: 0.0,
            env: 0.0,
            attack_step: 1.0,
            decay_step: 1.0,
            sustain_level: 1.0,
            release_step: 1.0,
            age: 0,
        }
    }
}

pub(crate) struct SamplerEngine {
    sample_rate: f64,
    age_counter: u64,
    pads: [Option<Arc<SampleBuffer>>; NUM_PADS],
    configs: [PadConfig; NUM_PADS],
    voices: [Voice; MAX_VOICES],
}

impl Default for SamplerEngine {
    fn default() -> Self {
        Self::new(DEFAULT_SAMPLE_RATE)
    }
}

impl SamplerEngine {
    #[must_use]
    pub(crate) fn new(sample_rate: f64) -> Self {
        let mut engine = Self {
            sample_rate: DEFAULT_SAMPLE_RATE,
            age_counter: 0,
            pads: std::array::from_fn(|_| None),
            configs: [PadConfig::default(); NUM_PADS],
            voices: std::array::from_fn(|_| Voice::idle()),
        };
        engine.set_sample_rate(sample_rate);
        engine
    }

    pub(crate) fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = if sample_rate > 0.0 && sample_rate.is_finite() {
            sample_rate
        } else {
            DEFAULT_SAMPLE_RATE
        };
    }

    pub(crate) fn sync_pads(
        &mut self,
        configs: &[PadConfig; NUM_PADS],
        buffers: &[Option<Arc<SampleBuffer>>; NUM_PADS],
    ) {
        self.configs = *configs;
        for (slot, src) in self.pads.iter_mut().zip(buffers.iter()) {
            *slot = src.as_ref().map(Arc::clone);
        }
    }

    pub(crate) fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.stage = EnvStage::Idle;
            voice.buffer = None;
        }
        self.age_counter = 0;
    }

    pub(crate) fn note_on(
        &mut self,
        channel: i16,
        pitch: i16,
        velocity: f32,
        tuning_cents: f32,
        note_id: i32,
    ) {
        if velocity <= 0.0 {
            self.note_off(channel, pitch, note_id);
            return;
        }

        // Trigger every unmuted loaded pad whose key range includes this MIDI note (layering).
        for pad_idx in 0..NUM_PADS {
            let cfg = self.configs[pad_idx];
            if cfg.muted || pitch < cfg.low_note || pitch > cfg.high_note {
                continue;
            }
            if let Some(buffer) = self.pads[pad_idx].as_ref().map(Arc::clone) {
                self.spawn_voice(
                    pad_idx,
                    buffer,
                    cfg,
                    channel,
                    pitch,
                    velocity,
                    tuning_cents,
                    note_id,
                    false,
                );
            }
        }
    }

    pub(crate) fn trigger_pad_direct(&mut self, pad_idx: usize, velocity: f32) {
        if pad_idx >= NUM_PADS {
            return;
        }
        let cfg = self.configs[pad_idx];
        if let Some(buffer) = self.pads[pad_idx].as_ref().map(Arc::clone) {
            self.spawn_voice(
                pad_idx,
                buffer,
                cfg,
                0,
                cfg.root_note,
                velocity,
                0.0,
                -1,
                true,
            );
        }
    }

    pub(crate) fn release_pad_direct(&mut self, pad_idx: usize) {
        for voice in &mut self.voices {
            if matches!(voice.stage, EnvStage::Idle | EnvStage::Release) || voice.one_shot {
                continue;
            }
            if voice.direct_audition && voice.pad_idx == pad_idx {
                voice.stage = EnvStage::Release;
            }
        }
    }

    pub(crate) fn note_off(&mut self, channel: i16, pitch: i16, note_id: i32) {
        for voice in &mut self.voices {
            if matches!(voice.stage, EnvStage::Idle | EnvStage::Release)
                || voice.one_shot
                || voice.direct_audition
            {
                continue;
            }
            let matched = if note_id >= 0 && voice.note_id >= 0 {
                voice.note_id == note_id
            } else {
                voice.channel == channel && voice.pitch == pitch
            };
            if matched {
                voice.stage = EnvStage::Release;
            }
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        self.voices.iter().any(|v| v.stage != EnvStage::Idle)
    }

    #[inline]
    pub(crate) fn next_frame(&mut self, master_gain: f64) -> (f64, f64) {
        let mut out_l = 0.0;
        let mut out_r = 0.0;

        for voice in &mut self.voices {
            if voice.stage == EnvStage::Idle {
                continue;
            }

            let Some(ref buf) = voice.buffer else {
                voice.stage = EnvStage::Idle;
                continue;
            };

            if voice.pos >= voice.end_pos || buf.is_empty() {
                voice.stage = EnvStage::Idle;
                voice.buffer = None;
                continue;
            }

            // Advance 4-stage ADSR envelope.
            match voice.stage {
                EnvStage::Idle => continue,
                EnvStage::Attack => {
                    voice.env += voice.attack_step;
                    if voice.env >= 1.0 {
                        voice.env = 1.0;
                        voice.stage = EnvStage::Decay;
                    }
                }
                EnvStage::Decay => {
                    if voice.env > voice.sustain_level {
                        voice.env = (voice.env - voice.decay_step).max(voice.sustain_level);
                    }
                    if voice.env <= voice.sustain_level {
                        voice.env = voice.sustain_level;
                        voice.stage = EnvStage::Sustain;
                    }
                }
                EnvStage::Sustain => {}
                EnvStage::Release => {
                    voice.env -= voice.release_step;
                    if voice.env <= 0.0 {
                        voice.env = 0.0;
                        voice.stage = EnvStage::Idle;
                        voice.buffer = None;
                        continue;
                    }
                }
            }

            let idx0 = voice.pos as usize;
            let frac = voice.pos - (idx0 as f64);
            let idx1 = (idx0 + 1).min(buf.len() - 1);

            let s_l = f64::from(buf.left[idx0]) * (1.0 - frac) + f64::from(buf.left[idx1]) * frac;
            let s_r = f64::from(buf.right[idx0]) * (1.0 - frac) + f64::from(buf.right[idx1]) * frac;

            let amp = voice.env * voice.velocity;
            out_l += s_l * amp * voice.gain_l;
            out_r += s_r * amp * voice.gain_r;

            voice.pos += voice.rate;
        }

        (
            (out_l * master_gain).clamp(-1.0, 1.0),
            (out_r * master_gain).clamp(-1.0, 1.0),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_voice(
        &mut self,
        pad_idx: usize,
        buffer: Arc<SampleBuffer>,
        cfg: PadConfig,
        channel: i16,
        pitch: i16,
        velocity: f32,
        tuning_cents: f32,
        note_id: i32,
        direct_audition: bool,
    ) {
        if buffer.is_empty() {
            return;
        }
        let slot = self.allocate_voice_slot();
        self.age_counter = self.age_counter.wrapping_add(1);

        let len_f = buffer.len() as f64;
        let trim_start = f64::from(cfg.trim_start.clamp(0.0, 0.99));
        let trim_end = f64::from(cfg.trim_end.clamp(cfg.trim_start + 0.01, 1.0));
        let start_pos = trim_start * len_f;
        let end_pos = (trim_end * len_f).max(start_pos + 1.0).min(len_f);

        let base_ratio = f64::from(buffer.sample_rate) / self.sample_rate;
        let pitch_ratio = if cfg.pitch_track {
            let semitones =
                f64::from(pitch) - f64::from(cfg.root_note) + f64::from(tuning_cents) / 100.0;
            2.0_f64.powf(semitones / 12.0)
        } else {
            1.0
        };
        let rate = (base_ratio * pitch_ratio).max(0.01);

        // Constant-power stereo panning
        let pan = f64::from(cfg.pan.clamp(-1.0, 1.0));
        let angle = (pan + 1.0) * FRAC_PI_4;
        let pad_gain = f64::from(cfg.gain.clamp(0.0, 1.5));
        let gain_l = angle.cos() * pad_gain * std::f64::consts::SQRT_2 * 0.5;
        let gain_r = angle.sin() * pad_gain * std::f64::consts::SQRT_2 * 0.5;

        let attack_samples =
            (f64::from(cfg.attack_ms).max(MIN_RAMP_MS) * 0.001 * self.sample_rate).max(1.0);
        let decay_samples = (f64::from(cfg.decay_ms).max(5.0) * 0.001 * self.sample_rate).max(1.0);
        let release_samples =
            (f64::from(cfg.release_ms).max(5.0) * 0.001 * self.sample_rate).max(1.0);
        let sustain_level = f64::from(cfg.sustain.clamp(0.0, 1.0));

        self.voices[slot] = Voice {
            stage: EnvStage::Attack,
            pad_idx,
            channel,
            pitch,
            note_id,
            direct_audition,
            one_shot: cfg.one_shot,
            buffer: Some(buffer),
            pos: start_pos,
            end_pos,
            rate,
            velocity: f64::from(velocity.clamp(0.0, 1.0)),
            gain_l,
            gain_r,
            env: 0.0,
            attack_step: 1.0 / attack_samples,
            decay_step: (1.0 - sustain_level) / decay_samples,
            sustain_level,
            release_step: 1.0 / release_samples,
            age: self.age_counter,
        };
    }

    fn allocate_voice_slot(&self) -> usize {
        if let Some(idx) = self.voices.iter().position(|v| v.stage == EnvStage::Idle) {
            return idx;
        }
        let mut best_release: Option<(usize, f64)> = None;
        for (idx, voice) in self.voices.iter().enumerate() {
            if voice.stage == EnvStage::Release {
                match best_release {
                    None => best_release = Some((idx, voice.env)),
                    Some((_, min_env)) if voice.env < min_env => {
                        best_release = Some((idx, voice.env));
                    }
                    _ => {}
                }
            }
        }
        if let Some((idx, _)) = best_release {
            return idx;
        }
        self.voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age)
            .map_or(0, |(idx, _)| idx)
    }
}

/// Synthesizes a built-in C3 (130.81 Hz) warm stereo electric-piano sample so Pad 1 plays out of the box.
#[must_use]
pub(crate) fn create_starter_sample() -> SampleBuffer {
    let sr = 44_100usize;
    let frames = sr * 2;
    let freq = 130.8128_f64; // C3 (MIDI 48)
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);

    for i in 0..frames {
        let t = (i as f64) / (sr as f64);
        let env = (-t * 1.4).exp() * (t / 0.004).min(1.0);
        let tine = (-t * 11.0).exp() * 0.25 * (TAU * freq * 4.0 * t).sin();
        let body_l =
            0.65 * (TAU * freq * t).sin() + 0.22 * (TAU * freq * 2.0 * t).sin() * (-t * 2.5).exp();
        let body_r = 0.65 * (TAU * freq * 1.0018 * t).sin()
            + 0.22 * (TAU * freq * 2.0 * 1.0018 * t).sin() * (-t * 2.5).exp();

        left.push(((body_l + tine) * env * 0.7) as f32);
        right.push(((body_r + tine) * env * 0.7) as f32);
    }

    SampleBuffer::from_stereo(44_100, left, right)
}

// ============================================================================
// Binary project state serialization for VST3 IBStream
// ============================================================================

pub(crate) struct DecodedPadState {
    pub(crate) name: String,
    pub(crate) file_path: Option<String>,
    pub(crate) config: PadConfig,
    pub(crate) embedded_audio: Option<SampleBuffer>,
}

pub(crate) struct DecodedState {
    pub(crate) master_gain: f64,
    pub(crate) pads: Vec<DecodedPadState>,
}

#[must_use]
pub(crate) fn encode_state(master_gain: f64, pads: &[PadState; NUM_PADS]) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(STATE_MAGIC);
    out.extend_from_slice(&STATE_VERSION_V2.to_le_bytes());
    out.extend_from_slice(&master_gain.to_le_bytes());

    for pad in pads {
        write_str(&mut out, &pad.name);
        write_str(&mut out, pad.file_path.as_deref().unwrap_or(""));

        let c = pad.config;
        out.extend_from_slice(&c.low_note.to_le_bytes());
        out.extend_from_slice(&c.high_note.to_le_bytes());
        out.extend_from_slice(&c.root_note.to_le_bytes());
        let flags =
            u8::from(c.pitch_track) | (u8::from(c.one_shot) << 1) | (u8::from(c.muted) << 2);
        out.push(flags);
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
    if version != STATE_VERSION_V1 && version != STATE_VERSION_V2 {
        return None;
    }
    let master_gain = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let mut cursor = 16;
    let mut pads = Vec::with_capacity(NUM_PADS);

    for _ in 0..NUM_PADS {
        let name = read_str(bytes, &mut cursor)?;
        let path_str = read_str(bytes, &mut cursor)?;
        let file_path = if path_str.is_empty() {
            None
        } else {
            Some(path_str)
        };

        let low_note = read_i16(bytes, &mut cursor)?.clamp(0, 127);
        let high_note = read_i16(bytes, &mut cursor)?.clamp(low_note, 127);
        let root_note = read_i16(bytes, &mut cursor)?.clamp(0, 127);
        let flags = *bytes.get(cursor)?;
        cursor += 1;

        let config = PadConfig {
            low_note,
            high_note,
            root_note,
            pitch_track: (flags & 1) != 0,
            one_shot: (flags & 2) != 0,
            muted: (flags & 4) != 0,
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
        if version == STATE_VERSION_V2 {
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
            config,
            embedded_audio,
        });
    }

    Some(DecodedState { master_gain, pads })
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

impl SampleBuffer {
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.left.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constant_buffer(value: f32, frames: usize) -> Arc<SampleBuffer> {
        Arc::new(SampleBuffer::from_stereo(
            48_000,
            vec![value; frames],
            vec![value; frames],
        ))
    }

    #[test]
    fn layers_overlapping_pads_and_respects_key_ranges() {
        let mut engine = SamplerEngine::new(48_000.0);
        let mut configs = [PadConfig::default(); NUM_PADS];
        configs[0].low_note = 48;
        configs[0].high_note = 72;
        configs[0].gain = 1.0;
        configs[0].attack_ms = 0.0;
        configs[0].sustain = 1.0;

        configs[1].low_note = 60;
        configs[1].high_note = 84;
        configs[1].gain = 1.0;
        configs[1].attack_ms = 0.0;
        configs[1].sustain = 1.0;

        let mut buffers: [Option<Arc<SampleBuffer>>; NUM_PADS] = std::array::from_fn(|_| None);
        buffers[0] = Some(constant_buffer(0.4, 4_000));
        buffers[1] = Some(constant_buffer(0.3, 4_000));
        engine.sync_pads(&configs, &buffers);

        // MIDI 52 triggers only Pad 0.
        engine.note_on(0, 52, 1.0, 0.0, 1);
        let mut single_peak = 0.0_f64;
        for _ in 0..200 {
            single_peak = single_peak.max(engine.next_frame(1.0).0);
        }
        engine.reset();

        // MIDI 64 sits in overlap -> triggers BOTH Pad 0 and Pad 1.
        engine.note_on(0, 64, 1.0, 0.0, 2);
        let mut layered_peak = 0.0_f64;
        for _ in 0..200 {
            layered_peak = layered_peak.max(engine.next_frame(1.0).0);
        }

        assert!(
            layered_peak > single_peak * 1.5,
            "expected layered peak ({layered_peak}) > single ({single_peak})"
        );
    }

    #[test]
    fn adsr_release_silences_normal_voice_while_one_shot_completes() {
        let mut engine = SamplerEngine::new(48_000.0);
        let mut configs = [PadConfig::default(); NUM_PADS];
        configs[0].one_shot = false;
        configs[0].release_ms = 10.0;
        configs[1].one_shot = true;

        let mut buffers: [Option<Arc<SampleBuffer>>; NUM_PADS] = std::array::from_fn(|_| None);
        buffers[0] = Some(constant_buffer(0.5, 48_000));
        buffers[1] = Some(constant_buffer(0.5, 2_000));
        engine.sync_pads(&configs, &buffers);

        // Trigger Pad 0 (normal) and release it -> must finish shortly after 10ms (480 samples).
        engine.trigger_pad_direct(0, 1.0);
        for _ in 0..200 {
            engine.next_frame(1.0);
        }
        engine.release_pad_direct(0);
        for _ in 0..800 {
            engine.next_frame(1.0);
        }
        assert!(!engine.is_active());

        // Trigger Pad 1 (one-shot) and immediately release -> must keep playing until buffer ends.
        engine.trigger_pad_direct(1, 1.0);
        engine.release_pad_direct(1);
        for _ in 0..500 {
            engine.next_frame(1.0);
        }
        assert!(engine.is_active());
        for _ in 0..2_000 {
            engine.next_frame(1.0);
        }
        assert!(!engine.is_active());
    }

    #[test]
    fn binary_state_round_trips_all_pads() {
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

        let encoded = encode_state(0.65, &pads);
        let decoded = decode_state(&encoded).expect("valid state");
        assert!((decoded.master_gain - 0.65).abs() < 1e-9);
        assert_eq!(decoded.pads.len(), NUM_PADS);
        assert_eq!(decoded.pads[0].name, "Rhodes");
        assert_eq!(
            decoded.pads[0].file_path.as_deref(),
            Some("C:\\Samples\\Rhodes.wav")
        );
        assert_eq!(decoded.pads[0].config, pads[0].config);
        assert!(decoded.pads[0].embedded_audio.is_none());

        let rec = decoded.pads[1]
            .embedded_audio
            .as_ref()
            .expect("recorded audio embedded");
        assert_eq!(rec.len(), 64);
        assert!((rec.left[0] - 0.5).abs() < 1e-3);
    }
}
