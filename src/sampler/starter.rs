//! Built-in synthesized starter samples and the factory 8-pad drumkit.

use std::f64::consts::TAU;
use std::sync::Arc;

use super::{NUM_PADS, PadConfig, PadState};
use crate::wav::SampleBuffer;

const SYNTH_SAMPLE_RATE: usize = 44_100;
const SYNTH_SAMPLE_RATE_U32: u32 = 44_100;

/// Built-in synthesized sample identifiers stored in presets and VST3 project state.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltInSample {
    /// Legacy v1/v2 warm electric piano starter sample (preserved for backward compatibility).
    WarmKeys = 1,
    Kick = 2,
    Snare = 3,
    Clap = 4,
    ClosedHat = 5,
    OpenHat = 6,
    LowTom = 7,
    MidTom = 8,
    HighTom = 9,
}

impl BuiltInSample {
    #[must_use]
    pub(crate) const fn id(self) -> u8 {
        self as u8
    }

    #[must_use]
    pub(crate) const fn from_id(id: u8) -> Option<Self> {
        match id {
            1 => Some(Self::WarmKeys),
            2 => Some(Self::Kick),
            3 => Some(Self::Snare),
            4 => Some(Self::Clap),
            5 => Some(Self::ClosedHat),
            6 => Some(Self::OpenHat),
            7 => Some(Self::LowTom),
            8 => Some(Self::MidTom),
            9 => Some(Self::HighTom),
            _ => None,
        }
    }

    #[must_use]
    pub(crate) fn synthesize(self) -> SampleBuffer {
        match self {
            Self::WarmKeys => synthesize_warm_keys(),
            Self::Kick => synthesize_kick(),
            Self::Snare => synthesize_snare(),
            Self::Clap => synthesize_clap(),
            Self::ClosedHat => synthesize_hat(0.085, 36.0, 0xA1B2_C3D4),
            Self::OpenHat => synthesize_hat(0.38, 6.5, 0x5E6F_7A8B),
            Self::LowTom => synthesize_tom(128.0, 74.0, 0.34, 8.5, 0x1122_3344),
            Self::MidTom => synthesize_tom(178.0, 108.0, 0.28, 10.5, 0x2233_4455),
            Self::HighTom => synthesize_tom(242.0, 152.0, 0.21, 13.5, 0x3344_5566),
        }
    }
}

/// Builds the full 8-pad read-only factory drumkit preset mapped to standard GM drum notes.
#[must_use]
pub(crate) fn create_default_drumkit_pads() -> [PadState; NUM_PADS] {
    struct DrumSpec {
        name: &'static str,
        sample: BuiltInSample,
        note: i16,
        gain: f32,
        pan: f32,
        decay_ms: f32,
        release_ms: f32,
    }

    const SPECS: [DrumSpec; NUM_PADS] = [
        DrumSpec {
            name: "Kick",
            sample: BuiltInSample::Kick,
            note: 36, // C2
            gain: 0.92,
            pan: 0.0,
            decay_ms: 280.0,
            release_ms: 120.0,
        },
        DrumSpec {
            name: "Snare",
            sample: BuiltInSample::Snare,
            note: 38, // D2
            gain: 0.88,
            pan: 0.0,
            decay_ms: 220.0,
            release_ms: 110.0,
        },
        DrumSpec {
            name: "Clap",
            sample: BuiltInSample::Clap,
            note: 39, // D#2
            gain: 0.82,
            pan: -0.12,
            decay_ms: 240.0,
            release_ms: 120.0,
        },
        DrumSpec {
            name: "Closed Hat",
            sample: BuiltInSample::ClosedHat,
            note: 42, // F#2
            gain: 0.76,
            pan: 0.24,
            decay_ms: 85.0,
            release_ms: 50.0,
        },
        DrumSpec {
            name: "Open Hat",
            sample: BuiltInSample::OpenHat,
            note: 46, // A#2
            gain: 0.74,
            pan: 0.28,
            decay_ms: 360.0,
            release_ms: 160.0,
        },
        DrumSpec {
            name: "Low Tom",
            sample: BuiltInSample::LowTom,
            note: 43, // G2
            gain: 0.86,
            pan: 0.34,
            decay_ms: 300.0,
            release_ms: 140.0,
        },
        DrumSpec {
            name: "Mid Tom",
            sample: BuiltInSample::MidTom,
            note: 45, // A2
            gain: 0.85,
            pan: -0.06,
            decay_ms: 260.0,
            release_ms: 120.0,
        },
        DrumSpec {
            name: "High Tom",
            sample: BuiltInSample::HighTom,
            note: 48, // C3
            gain: 0.85,
            pan: -0.32,
            decay_ms: 210.0,
            release_ms: 90.0,
        },
    ];

    std::array::from_fn(|i| {
        let spec = &SPECS[i];
        PadState {
            name: String::from(spec.name),
            file_path: None,
            is_recorded: false,
            built_in: Some(spec.sample),
            config: PadConfig {
                low_note: spec.note,
                high_note: spec.note,
                root_note: spec.note,
                pitch_track: false,
                one_shot: true,
                muted: false,
                gain: spec.gain,
                pan: spec.pan,
                trim_start: 0.0,
                trim_end: 1.0,
                attack_ms: 1.5,
                decay_ms: spec.decay_ms,
                sustain: 1.0,
                release_ms: spec.release_ms,
            },
            buffer: Some(Arc::new(spec.sample.synthesize())),
        }
    })
}

/// Deterministic xorshift32 noise source in `[-1.0, 1.0]` for repeatable drum synthesis.
struct NoiseRng(u32);

impl NoiseRng {
    const fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9E37_79B9 } else { seed })
    }

    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (f64::from(x) / f64::from(u32::MAX)) * 2.0 - 1.0
    }
}

fn synthesize_warm_keys() -> SampleBuffer {
    let frames = SYNTH_SAMPLE_RATE * 2;
    let freq = 130.8128_f64; // C3 (MIDI 48)
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        let env = (-t * 1.4).exp() * (t / 0.004).min(1.0);
        let tine = (-t * 11.0).exp() * 0.25 * (TAU * freq * 4.0 * t).sin();
        let body_l =
            0.65 * (TAU * freq * t).sin() + 0.22 * (TAU * freq * 2.0 * t).sin() * (-t * 2.5).exp();
        let body_r = 0.65 * (TAU * freq * 1.0018 * t).sin()
            + 0.22 * (TAU * freq * 2.0 * 1.0018 * t).sin() * (-t * 2.5).exp();

        left.push(((body_l + tine) * env * 0.7) as f32);
        right.push(((body_r + tine) * env * 0.7) as f32);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

fn synthesize_kick() -> SampleBuffer {
    let duration_s = 0.38;
    let frames = (SYNTH_SAMPLE_RATE as f64 * duration_s) as usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut phase = 0.0_f64;

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        let freq = 46.0 + 118.0 * (-t * 36.0).exp();
        phase += TAU * freq / (SYNTH_SAMPLE_RATE as f64);
        let body_env = (-t * 8.2).exp() * (t / 0.0015).min(1.0);
        let click_env = (-t * 260.0).exp();
        let click = (TAU * 1_650.0 * t).sin() * click_env * 0.35;
        let sample = ((phase.sin() * 1.15).tanh() * body_env * 0.88 + click) * fade_tail(i, frames);
        left.push(sample as f32);
        right.push(sample as f32);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

fn synthesize_snare() -> SampleBuffer {
    let duration_s = 0.25;
    let frames = (SYNTH_SAMPLE_RATE as f64 * duration_s) as usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut rng_l = NoiseRng::new(0x1357_9BDF);
    let mut rng_r = NoiseRng::new(0x2468_ACE1);
    let mut phase = 0.0_f64;
    let mut prev_l = 0.0_f64;
    let mut prev_r = 0.0_f64;

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        let tone_freq = 175.0 + 55.0 * (-t * 48.0).exp();
        phase += TAU * tone_freq / (SYNTH_SAMPLE_RATE as f64);
        let tone = phase.sin() * (-t * 22.0).exp() * 0.52;

        // Simple 1-pole high-pass snare wires for crisp top-end crack.
        let nl = rng_l.next_f64();
        let nr = rng_r.next_f64();
        let hp_l = nl - prev_l * 0.55;
        let hp_r = nr - prev_r * 0.55;
        prev_l = nl;
        prev_r = nr;

        let noise_env = (-t * 16.5).exp() * (t / 0.001).min(1.0);
        let tail = fade_tail(i, frames);
        let sl = ((tone + hp_l * noise_env * 0.62) * 0.92 * tail).clamp(-1.0, 1.0);
        let sr = ((tone + hp_r * noise_env * 0.62) * 0.92 * tail).clamp(-1.0, 1.0);
        left.push(sl as f32);
        right.push(sr as f32);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

fn synthesize_clap() -> SampleBuffer {
    let duration_s = 0.27;
    let frames = (SYNTH_SAMPLE_RATE as f64 * duration_s) as usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut rng_l = NoiseRng::new(0xCAFE_BABE);
    let mut rng_r = NoiseRng::new(0xBEEF_F00D);
    let mut lp_l = 0.0_f64;
    let mut lp_r = 0.0_f64;
    let mut hp_l = 0.0_f64;
    let mut hp_r = 0.0_f64;

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        // Three tight hand bursts followed by a diffused room tail.
        let burst = |offset: f64, rate: f64| -> f64 {
            if t >= offset {
                (-(t - offset) * rate).exp()
            } else {
                0.0
            }
        };
        let env = (burst(0.0, 140.0) * 0.85
            + burst(0.011, 140.0) * 0.8
            + burst(0.022, 130.0) * 0.9
            + burst(0.028, 17.0) * 0.72)
            .min(1.25);

        let nl = rng_l.next_f64();
        let nr = rng_r.next_f64();
        lp_l += 0.35 * (nl - lp_l);
        lp_r += 0.35 * (nr - lp_r);
        hp_l += 0.08 * (lp_l - hp_l);
        hp_r += 0.08 * (lp_r - hp_r);
        let bp_l = lp_l - hp_l;
        let bp_r = lp_r - hp_r;

        let tail = fade_tail(i, frames);
        left.push(((bp_l * env * 1.45).tanh() * 0.82 * tail) as f32);
        right.push(((bp_r * env * 1.45).tanh() * 0.82 * tail) as f32);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

fn synthesize_hat(duration_s: f64, decay_rate: f64, seed: u32) -> SampleBuffer {
    const RATIOS: [f64; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
    let frames = (SYNTH_SAMPLE_RATE as f64 * duration_s) as usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut rng_l = NoiseRng::new(seed);
    let mut rng_r = NoiseRng::new(seed ^ 0x55AA_33CC);
    let mut prev_l = 0.0_f64;
    let mut prev_r = 0.0_f64;

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        let mut metal = 0.0_f64;
        for &freq in &RATIOS {
            let sq = if (TAU * freq * 6.5 * t).sin() >= 0.0 {
                1.0
            } else {
                -1.0
            };
            metal += sq;
        }
        metal /= RATIOS.len() as f64;

        let nl = rng_l.next_f64();
        let nr = rng_r.next_f64();
        let hp_l = nl - prev_l * 0.85;
        let hp_r = nr - prev_r * 0.85;
        prev_l = nl;
        prev_r = nr;

        let env = (-t * decay_rate).exp() * (t / 0.001).min(1.0);
        let tail = fade_tail(i, frames);
        let sl = ((metal * 0.34 + hp_l * 0.52) * env * 0.78 * tail).clamp(-1.0, 1.0);
        let sr = ((metal * 0.34 + hp_r * 0.52) * env * 0.78 * tail).clamp(-1.0, 1.0);
        left.push(sl as f32);
        right.push(sr as f32);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

fn synthesize_tom(
    start_hz: f64,
    end_hz: f64,
    duration_s: f64,
    decay_rate: f64,
    seed: u32,
) -> SampleBuffer {
    let frames = (SYNTH_SAMPLE_RATE as f64 * duration_s) as usize;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut rng = NoiseRng::new(seed);
    let mut phase = 0.0_f64;

    for i in 0..frames {
        let t = (i as f64) / (SYNTH_SAMPLE_RATE as f64);
        let freq = end_hz + (start_hz - end_hz) * (-t * 24.0).exp();
        phase += TAU * freq / (SYNTH_SAMPLE_RATE as f64);
        let body = (phase.sin() + 0.24 * (phase * 1.58).sin() * (-t * 20.0).exp())
            * (-t * decay_rate).exp()
            * (t / 0.0015).min(1.0);
        let stick = rng.next_f64() * (-t * 190.0).exp() * 0.28;
        let tail = fade_tail(i, frames);
        let s = ((body * 0.86 + stick).tanh() * 0.85 * tail) as f32;
        left.push(s);
        right.push(s);
    }

    SampleBuffer::from_stereo(SYNTH_SAMPLE_RATE_U32, left, right)
}

#[inline]
fn fade_tail(idx: usize, total: usize) -> f64 {
    let fade_len = (total / 16).clamp(1, 256);
    let remaining = total.saturating_sub(idx);
    if remaining < fade_len {
        remaining as f64 / fade_len as f64
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sample_ids_round_trip_and_synthesize_non_silent_audio() {
        let all = [
            BuiltInSample::WarmKeys,
            BuiltInSample::Kick,
            BuiltInSample::Snare,
            BuiltInSample::Clap,
            BuiltInSample::ClosedHat,
            BuiltInSample::OpenHat,
            BuiltInSample::LowTom,
            BuiltInSample::MidTom,
            BuiltInSample::HighTom,
        ];
        assert_eq!(BuiltInSample::from_id(0), None);
        assert_eq!(BuiltInSample::from_id(99), None);

        for sample in all {
            assert_eq!(BuiltInSample::from_id(sample.id()), Some(sample));
            let buf = sample.synthesize();
            assert!(!buf.is_empty());
            let peak = buf
                .left
                .iter()
                .chain(buf.right.iter())
                .map(|s| s.abs())
                .fold(0.0_f32, f32::max);
            assert!(peak > 0.15, "sample {sample:?} peak too quiet: {peak}");
            assert!(peak <= 1.0, "sample {sample:?} clipped: {peak}");
        }
    }

    #[test]
    fn default_drumkit_populates_all_eight_pads_on_distinct_notes() {
        let pads = create_default_drumkit_pads();
        let mut notes = std::collections::HashSet::new();
        for pad in &pads {
            assert!(pad.buffer.is_some());
            assert!(pad.built_in.is_some());
            assert!(pad.config.one_shot);
            assert!(!pad.config.pitch_track);
            assert_eq!(pad.config.low_note, pad.config.high_note);
            assert_eq!(pad.config.low_note, pad.config.root_note);
            assert!(notes.insert(pad.config.root_note));
        }
        // C3 (MIDI 48) is mapped so hosts and smoke tests triggering C3 hear audio out of the box.
        assert!(notes.contains(&48));
    }
}
