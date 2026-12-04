//! The generated recording: a tone whose pitch changes every 100 ms, so that sound that is
//! missing, repeated or moved shows.

use std::{f64::consts::TAU, time::Duration};

/// Samples per second.
pub const RATE: u32 = 48_000;

/// Each pitch lasts this many samples, 100 ms.
const SEGMENT: u64 = 4_800;

/// The fade in at the start, 50 ms, because AAC encoders reproduce a quicker edge less
/// exactly.
const FADE: u64 = 2_400;

/// How many samples play in `time`.
pub fn samples_in(time: Duration) -> u64 {
    time.as_secs() * u64::from(RATE) + u64::from(time.subsec_micros()) * u64::from(RATE) / 1_000_000
}

/// `count` samples from sample `start` on.
pub fn samples(start: u64, count: usize) -> Vec<i16> {
    (start..start + count as u64).map(sample).collect()
}

fn sample(n: u64) -> i16 {
    let segment = n / SEGMENT;
    // A multiple of 10 Hz fits a whole number of cycles in 100 ms, so each pitch starts where
    // the last ended, at zero.
    let hertz = 200 + 10 * (mix(segment) % 120);
    let seconds = (n % SEGMENT) as f64 / f64::from(RATE);
    let fade = (n as f64 / FADE as f64).min(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a sine within the i16 range"
    )]
    let value = ((TAU * hertz as f64 * seconds).sin() * fade * 16_384.0).round() as i16;
    value
}

/// SplitMix64's finalizer: a different, evenly spread number for each segment.
fn mix(n: u64) -> u64 {
    let mut z = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
