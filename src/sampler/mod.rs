//! 8-pad polyphonic layered sampler DSP engine.

mod presets;
mod starter;
mod state;

use std::f64::consts::FRAC_PI_4;
use std::sync::Arc;

use crate::wav::SampleBuffer;

pub(crate) use presets::{
    DEFAULT_PRESET_NAME, LoadedPreset, PresetError, PresetLibrary, PresetSummary,
    default_preset_dir, pads_match_baseline,
};
pub(crate) use starter::{BuiltInSample, create_default_drumkit_pads};
pub(crate) use state::{DecodedState, decode_state, encode_state, encode_state_with_preset};

pub(crate) const NUM_PADS: usize = 8;
pub(crate) const MAX_VOICES: usize = 32;
pub(crate) const MAX_PAD_NAME_CHARS: usize = 24;
pub(crate) const DEFAULT_SAMPLE_RATE: f64 = 44_100.0;

#[must_use]
pub(crate) fn sanitize_pad_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_PAD_NAME_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else if trimmed.len() == cleaned.len() {
        Some(cleaned)
    } else {
        Some(trimmed.to_owned())
    }
}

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
    pub(crate) built_in: Option<BuiltInSample>,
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
            built_in: None,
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

    #[expect(clippy::too_many_arguments, reason = "internal voice spawn helper")]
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
}
