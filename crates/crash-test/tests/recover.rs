//! Recovers real AAC, and decodes what was recovered. `data/recording.aac` is the first 2 s of
//! the generated recording, encoded by FFmpeg 8.0.1 to AAC-LC at 96 kbps in ADTS:
//!
//!     ffmpeg -f s16le -ar 48000 -ac 1 -i two.raw -c:a aac -b:a 96k -f adts recording.aac

use std::ops::RangeInclusive;

use crash_test::{Method, adts, framed, report::Outcome};

const RECORDING: &[u8] = include_bytes!("data/recording.aac");
const FRAME: u64 = 1_024;

/// What may be kept of `frames` frames, in samples: the encoder delays the sound by one frame,
/// and the last frame decodes properly only with the one after it. The comparison counts whole
/// 10 ms.
fn keeps(frames: u64) -> RangeInclusive<u64> {
    let most = (frames * FRAME - FRAME).min(96_000);
    most - FRAME - 480..=most
}

fn kept(method: Method, file: &[u8]) -> u64 {
    let found = Outcome::of(method.recover(file));
    assert_eq!(found.problem, None);
    assert_eq!(found.windows, None);
    // At most the two frames above, and the padding that the encoder adds at the end.
    assert!(
        found.unmatched <= 3 * FRAME,
        "{} unmatched",
        found.unmatched
    );
    found.kept
}

#[test]
fn the_whole_recording_is_kept() {
    let kept = kept(Method::Adts, RECORDING);
    assert!((95_520..=96_000).contains(&kept), "kept {kept}");
}

#[test]
fn a_recording_cut_short_keeps_its_whole_frames() {
    for cut in [
        RECORDING.len() / 4,
        RECORDING.len() / 2,
        RECORDING.len() - 100,
    ] {
        let frames = adts::recover(&RECORDING[..cut]).unwrap().frames.len() as u64;
        let kept = kept(Method::Adts, &RECORDING[..cut]);
        assert!(keeps(frames).contains(&kept), "{frames} frames kept {kept}");
    }
}

#[test]
fn own_frames_keep_the_same_sound() {
    let aac = adts::recover(RECORDING).unwrap();
    let mut file = Vec::new();
    let mut writer = framed::Writer::new(&mut file, &aac.config).unwrap();
    for frame in &aac.frames {
        writer.frame(frame).unwrap();
    }
    assert_eq!(
        kept(Method::OwnFrames, &file),
        kept(Method::Adts, RECORDING)
    );
    let cut = file.len() / 3;
    let frames = framed::recover(&file[..cut]).unwrap().frames.len() as u64;
    let kept = kept(Method::OwnFrames, &file[..cut]);
    assert!(keeps(frames).contains(&kept), "{frames} frames kept {kept}");
}

#[test]
fn a_file_that_cannot_be_recovered_keeps_nothing() {
    let found = Outcome::of(Method::Adts.recover(&RECORDING[2..]));
    assert_eq!(
        (found.kept, found.unmatched, found.problem),
        (0, 0, Some("has no whole header at its start".into()))
    );
}
