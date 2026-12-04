//! Generates the recording, and measures how much of it a decoded file holds.

use std::time::Duration;

use crash_test::{measure, sound};

const SEGMENT: usize = 4_800;

/// The generated sound as a decoder gives it.
fn decoded(start: u64, count: usize) -> Vec<f32> {
    sound::samples(start, count)
        .into_iter()
        .map(|s| f32::from(s) / 32_768.0)
        .collect()
}

#[test]
fn the_pitch_changes_every_100_ms() {
    let sound = sound::samples(0, 1_000 * SEGMENT);
    let mut pitches = Vec::new();
    for segment in sound.chunks(SEGMENT) {
        // A whole number of cycles: each 100 ms starts and ends at zero, so nothing jumps.
        assert_eq!(segment[0], 0);
        // Each cycle but the first starts with a rise through zero.
        let rising = segment.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        pitches.push((rising + 1) * 10);
    }
    assert!(
        pitches.iter().all(|p| (200..1_400).contains(p)),
        "{pitches:?}"
    );
    let changes = pitches.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(changes > 980, "{changes} changes");
}

#[test]
fn the_sound_fades_in_over_50_ms_then_stays_as_loud() {
    let sound = sound::samples(0, 200 * SEGMENT);
    let rms = |samples: &[i16]| {
        let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (sum / samples.len() as f64).sqrt() / 32_768.0
    };
    assert!(rms(&sound[..120]) < 0.02);
    for segment in sound[2_400..].chunks(2_400) {
        let rms = rms(segment);
        assert!((0.34..0.37).contains(&rms), "{rms}");
    }
    let steepest = sound.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
    assert!(steepest < 3_000, "{steepest}");
}

#[test]
fn a_time_is_so_many_samples() {
    for (micros, samples) in [
        (1_000_000, 48_000),
        (1_500_000, 72_000),
        (2_000_021, 96_001),
    ] {
        assert_eq!(
            sound::samples_in(Duration::from_micros(micros)),
            samples,
            "{micros} µs"
        );
    }
}

#[test]
fn a_part_starts_where_it_is_asked_to() {
    let whole = sound::samples(0, 3 * SEGMENT);
    assert_eq!(sound::samples(1_234, 5_000), whole[1_234..6_234]);
}

#[test]
fn what_is_kept_is_the_sound_found_from_the_start_after_the_encoder_delay() {
    for delay in [0, 1_024, 2_112, 4_096] {
        let mut file = vec![0.0; delay];
        file.extend(decoded(0, 100 * SEGMENT));
        // What a decoder gives after the last whole frame: sound that is not the recording's.
        file.extend(vec![0.0; 700]);
        let found = measure::compare(&file);
        assert_eq!(found.kept, 100 * SEGMENT as u64, "delay {delay}");
        assert_eq!(found.unmatched, 700, "delay {delay}");
    }
}

#[test]
fn a_longer_delay_than_any_encoder_adds_is_not_looked_for() {
    let mut file = vec![0.0; 4_097];
    file.extend(decoded(0, 100 * SEGMENT));
    let found = measure::compare(&file);
    assert!(found.kept < SEGMENT as u64, "kept {}", found.kept);
}

#[test]
fn small_errors_are_the_encoder_and_large_ones_are_loss() {
    // AAC does not give back every sample exactly.
    let mut file = decoded(0, 50 * SEGMENT);
    for (n, sample) in file.iter_mut().enumerate() {
        *sample += if n % 2 == 0 { 0.045 } else { -0.045 };
    }
    let found = measure::compare(&file);
    assert_eq!((found.kept, found.unmatched), (50 * SEGMENT as u64, 0));

    let mut file = decoded(0, 50 * SEGMENT);
    // One 10 ms block.
    for sample in &mut file[100_320..100_800] {
        *sample += 0.055;
    }
    let found = measure::compare(&file);
    assert_eq!((found.kept, found.unmatched), (100_320, 139_680));
}

#[test]
fn a_gap_ends_what_is_kept() {
    // A gap that is not a whole number of cycles of any pitch.
    let mut file = decoded(0, 70_080);
    file.extend(decoded(70_080 + 1_001, 100_000));
    let found = measure::compare(&file);
    assert_eq!((found.kept, found.unmatched), (70_080, 100_000));
}

#[test]
fn the_shortest_sound_that_can_be_found_is_200_ms() {
    // The delay is found from 100 ms to 200 ms.
    let found = measure::compare(&decoded(0, 9_600));
    assert_eq!((found.kept, found.unmatched), (9_600, 0));
}

#[test]
fn too_little_sound_to_find_counts_as_none() {
    for length in [0, 100, 9_599] {
        let found = measure::compare(&decoded(0, length));
        assert_eq!(
            (found.kept, found.unmatched),
            (0, length as u64),
            "{length}"
        );
    }
}
