//! Built-in starter sample synthesis.

use std::f64::consts::TAU;

use crate::wav::SampleBuffer;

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
