//! Polyphonic MIDI sine-wave synthesizer with click-free attack and release ramps.

use std::f64::consts::TAU;

pub(crate) const MAX_VOICES: usize = 16;
const DEFAULT_SAMPLE_RATE: f64 = 44_100.0;
const ATTACK_SECONDS: f64 = 0.005;
const RELEASE_SECONDS: f64 = 0.025;
const VOICE_HEADROOM: f64 = 0.25;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceStage {
    Idle,
    Attack,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    stage: VoiceStage,
    channel: i16,
    pitch: i16,
    note_id: i32,
    velocity: f64,
    phase: f64,
    phase_inc: f64,
    env: f64,
    age: u64,
}

impl Voice {
    const fn new() -> Self {
        Self {
            stage: VoiceStage::Idle,
            channel: 0,
            pitch: 0,
            note_id: -1,
            velocity: 0.0,
            phase: 0.0,
            phase_inc: 0.0,
            env: 0.0,
            age: 0,
        }
    }
}

pub(crate) struct SineSynth {
    sample_rate: f64,
    attack_step: f64,
    release_step: f64,
    age_counter: u64,
    voices: [Voice; MAX_VOICES],
}

impl Default for SineSynth {
    fn default() -> Self {
        Self::new(DEFAULT_SAMPLE_RATE)
    }
}

impl SineSynth {
    #[must_use]
    pub(crate) fn new(sample_rate: f64) -> Self {
        let mut synth = Self {
            sample_rate: DEFAULT_SAMPLE_RATE,
            attack_step: 1.0,
            release_step: 1.0,
            age_counter: 0,
            voices: [Voice::new(); MAX_VOICES],
        };
        synth.set_sample_rate(sample_rate);
        synth
    }

    pub(crate) fn set_sample_rate(&mut self, sample_rate: f64) {
        let sr = if sample_rate > 0.0 && sample_rate.is_finite() {
            sample_rate
        } else {
            DEFAULT_SAMPLE_RATE
        };
        self.sample_rate = sr;
        self.attack_step = 1.0 / (ATTACK_SECONDS * sr).max(1.0);
        self.release_step = 1.0 / (RELEASE_SECONDS * sr).max(1.0);
    }

    pub(crate) fn reset(&mut self) {
        for voice in &mut self.voices {
            *voice = Voice::new();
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

        // Release any held voice already playing this key when note_id is unspecified.
        if note_id < 0 {
            for voice in &mut self.voices {
                if matches!(voice.stage, VoiceStage::Attack | VoiceStage::Sustain)
                    && voice.channel == channel
                    && voice.pitch == pitch
                {
                    voice.stage = VoiceStage::Release;
                }
            }
        }

        let slot = self.allocate_voice_slot();
        self.age_counter = self.age_counter.wrapping_add(1);

        let freq = midi_note_to_hz(pitch, tuning_cents);
        let vel = f64::from(velocity).clamp(0.0, 1.0);

        self.voices[slot] = Voice {
            stage: VoiceStage::Attack,
            channel,
            pitch,
            note_id,
            velocity: vel,
            phase: 0.0,
            phase_inc: freq / self.sample_rate,
            env: 0.0,
            age: self.age_counter,
        };
    }

    pub(crate) fn note_off(&mut self, channel: i16, pitch: i16, note_id: i32) {
        for voice in &mut self.voices {
            if matches!(voice.stage, VoiceStage::Idle | VoiceStage::Release) {
                continue;
            }
            let matched = if note_id >= 0 && voice.note_id >= 0 {
                voice.note_id == note_id
            } else {
                voice.channel == channel && voice.pitch == pitch
            };
            if matched {
                voice.stage = VoiceStage::Release;
            }
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_active(&self) -> bool {
        self.voices.iter().any(|v| v.stage != VoiceStage::Idle)
    }

    #[inline]
    pub(crate) fn next_sample(&mut self, master_gain: f64) -> f64 {
        let mut sum = 0.0;
        let attack_step = self.attack_step;
        let release_step = self.release_step;

        for voice in &mut self.voices {
            match voice.stage {
                VoiceStage::Idle => continue,
                VoiceStage::Attack => {
                    voice.env += attack_step;
                    if voice.env >= 1.0 {
                        voice.env = 1.0;
                        voice.stage = VoiceStage::Sustain;
                    }
                }
                VoiceStage::Sustain => {}
                VoiceStage::Release => {
                    voice.env -= release_step;
                    if voice.env <= 0.0 {
                        voice.env = 0.0;
                        voice.stage = VoiceStage::Idle;
                        continue;
                    }
                }
            }

            let sample = (voice.phase * TAU).sin();
            sum += sample * voice.env * voice.velocity * VOICE_HEADROOM;

            voice.phase += voice.phase_inc;
            if voice.phase >= 1.0 {
                voice.phase -= 1.0;
            }
        }

        (sum * master_gain).clamp(-1.0, 1.0)
    }

    fn allocate_voice_slot(&self) -> usize {
        if let Some(idx) = self.voices.iter().position(|v| v.stage == VoiceStage::Idle) {
            return idx;
        }

        // Prefer stealing the quietest releasing voice.
        let mut best_release: Option<(usize, f64)> = None;
        for (idx, voice) in self.voices.iter().enumerate() {
            if voice.stage == VoiceStage::Release {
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

        // Otherwise steal the oldest held voice.
        self.voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.age)
            .map_or(0, |(idx, _)| idx)
    }
}

#[inline]
#[must_use]
pub(crate) fn midi_note_to_hz(pitch: i16, tuning_cents: f32) -> f64 {
    let semitones = f64::from(pitch) - 69.0 + f64::from(tuning_cents) / 100.0;
    440.0 * 2.0_f64.powf(semitones / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_pitch_conversion_matches_12tet() {
        assert!((midi_note_to_hz(69, 0.0) - 440.0).abs() < 1e-9);
        assert!((midi_note_to_hz(57, 0.0) - 220.0).abs() < 1e-9);
        assert!((midi_note_to_hz(81, 0.0) - 880.0).abs() < 1e-9);
        assert!((midi_note_to_hz(69, 1200.0) - 880.0).abs() < 1e-6);
    }

    #[test]
    fn silent_until_note_on() {
        let mut synth = SineSynth::new(48_000.0);
        assert!(!synth.is_active());
        for _ in 0..128 {
            assert_eq!(synth.next_sample(1.0), 0.0);
        }
    }

    #[test]
    fn generates_440hz_sine_and_releases_cleanly() {
        let sr = 48_000.0;
        let mut synth = SineSynth::new(sr);
        synth.note_on(0, 69, 1.0, 0.0, 1);
        assert!(synth.is_active());

        // Skip past 5 ms attack ramp (240 samples) into steady sustain.
        for _ in 0..480 {
            synth.next_sample(1.0);
        }

        // Measure 1 second of sustained audio: expect ~440 rising zero-crossings and peak ~0.25.
        let mut prev = synth.next_sample(1.0);
        let mut peak = prev.abs();
        let mut rising_crossings: i32 = 0;
        for _ in 0..48_000 {
            let cur = synth.next_sample(1.0);
            if cur.abs() > peak {
                peak = cur.abs();
            }
            if prev <= 0.0 && cur > 0.0 {
                rising_crossings += 1;
            }
            prev = cur;
        }
        assert!(
            (rising_crossings - 440).abs() <= 1,
            "got {rising_crossings}"
        );
        assert!((peak - VOICE_HEADROOM).abs() < 0.01, "got peak {peak}");

        // Release note and confirm full silence after 25 ms (1200 samples).
        synth.note_off(0, 69, 1);
        for _ in 0..2_000 {
            synth.next_sample(1.0);
        }
        assert!(!synth.is_active());
        assert_eq!(synth.next_sample(1.0), 0.0);
    }

    #[test]
    fn supports_polyphony_and_voice_stealing() {
        let mut synth = SineSynth::new(48_000.0);
        for i in 0..(MAX_VOICES + 4) {
            let pitch = 48 + i16::try_from(i).expect("voice index fits in i16");
            let note_id = i32::try_from(i).expect("voice index fits in i32");
            synth.note_on(0, pitch, 0.8, 0.0, note_id);
        }
        assert!(synth.is_active());
        let mut max_amp = 0.0_f64;
        for _ in 0..512 {
            max_amp = max_amp.max(synth.next_sample(1.0).abs());
        }
        assert!(max_amp > 0.1 && max_amp <= 1.0);
    }
}
