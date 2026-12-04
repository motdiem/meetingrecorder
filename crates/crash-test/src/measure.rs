//! Measures how much of the generated recording a decoded file holds.

use std::ops::Range;

use crate::sound;

/// Compared 10 ms at a time.
const BLOCK: usize = 480;

/// The most that an encoder delays the sound. AAC encoders commonly delay it by 1,024 or 2,112
/// samples.
const MOST_DELAY: usize = 4_096;

/// Where the delay is found: 100 ms just after the fade in.
const PROBE: Range<usize> = 4_800..9_600;

/// The largest RMS error in a block of sound that counts as kept. AAC at 96 kbps does not give
/// back every sample exactly, but stays well below this.
const LIMIT: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// Samples of the recording that the file holds from its start, in whole blocks.
    pub kept: u64,
    /// Samples decoded after those, which are not the recording: about one AAC frame is
    /// normal, because the last frame decodes properly only with the one after it.
    pub unmatched: u64,
}

/// `decoded` is samples between -1 and 1. Its start may be silence the encoder added.
pub fn compare(decoded: &[f32]) -> Comparison {
    // The RMS error of the decoded samples from `at` on, against `wanted`.
    let error = |at: usize, wanted: &[i16]| {
        let sum: f64 = decoded[at..][..wanted.len()]
            .iter()
            .zip(wanted)
            .map(|(&got, &wanted)| (f64::from(got) - f64::from(wanted) / 32_768.0).powi(2))
            .sum();
        (sum / wanted.len() as f64).sqrt()
    };
    let probe = sound::samples(PROBE.start as u64, PROBE.len());
    let found = (0..=MOST_DELAY)
        .filter(|delay| delay + PROBE.end <= decoded.len())
        .map(|delay| (delay, error(delay + PROBE.start, &probe)))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((delay, _)) = found else {
        return Comparison {
            kept: 0,
            unmatched: decoded.len() as u64,
        };
    };
    let blocks = (decoded.len() - delay) / BLOCK;
    let kept = (0..blocks)
        .take_while(|block| {
            let start = block * BLOCK;
            error(delay + start, &sound::samples(start as u64, BLOCK)) < LIMIT
        })
        .count()
        * BLOCK;
    Comparison {
        kept: kept as u64,
        unmatched: (decoded.len() - delay - kept) as u64,
    }
}
