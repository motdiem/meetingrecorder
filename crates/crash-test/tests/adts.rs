//! Recovers the frames of ADTS files, whole, cut short, and with a damaged end.

use crash_test::{Aac, adts};

/// An ADTS header for AAC-LC at 48 kHz in mono, as ISO/IEC 13818-7 lays it out.
fn header(payload: usize, with_crc: bool) -> Vec<u8> {
    let length = payload + if with_crc { 9 } else { 7 };
    let mut bits: u64 = 0xFFF; // sync
    bits = bits << 1; // MPEG-4
    bits = bits << 2; // layer
    bits = bits << 1 | u64::from(!with_crc); // protection absent
    bits = bits << 2 | 1; // profile: object type 2, LC
    bits = bits << 4 | 3; // 48 kHz
    bits = bits << 1;
    bits = bits << 3 | 1; // mono
    bits = bits << 4; // original, home, and the copyright bits
    bits = bits << 13 | length as u64;
    bits = bits << 11 | 0x7FF; // variable bit rate
    bits = bits << 2; // one raw data block
    let mut header = bits.to_be_bytes()[1..].to_vec();
    if with_crc {
        header.extend([0x12, 0x34]);
    }
    header
}

fn file(frames: &[&[u8]], with_crc: bool) -> Vec<u8> {
    frames
        .iter()
        .flat_map(|frame| [header(frame.len(), with_crc), frame.to_vec()].concat())
        .collect()
}

fn aac(frames: &[&[u8]]) -> Aac {
    Aac {
        config: vec![0x11, 0x88],
        frames: frames.iter().map(|f| f.to_vec()).collect(),
    }
}

const FRAMES: [&[u8]; 3] = [&[1, 2, 3], &[4; 300], &[5]];

#[test]
fn the_header_is_as_the_standard_lays_it_out() {
    // A 301-byte frame of AAC-LC at 48 kHz in mono, as FFmpeg 7 writes it.
    assert_eq!(
        header(294, false),
        [0xFF, 0xF1, 0x4C, 0x40, 0x25, 0xBF, 0xFC]
    );
}

#[test]
fn a_whole_file_is_recovered_whole() {
    for with_crc in [false, true] {
        assert_eq!(adts::recover(&file(&FRAMES, with_crc)), Some(aac(&FRAMES)));
    }
}

#[test]
fn a_file_cut_anywhere_keeps_every_frame_before_the_cut() {
    let file = file(&FRAMES, false);
    let ends = [0, 10, 10 + 307, file.len()];
    for cut in 0..=file.len() {
        let kept = ends.iter().take_while(|&&end| end <= cut).count() - 1;
        let expected = (cut >= 7).then(|| aac(&FRAMES[..kept]));
        assert_eq!(adts::recover(&file[..cut]), expected, "cut at {cut}");
    }
}

#[test]
fn zeros_end_the_recording_and_take_the_frame_before_them() {
    // With no checksum, zeros in a frame cannot be told from sound, so a frame counts only once
    // the next header starts. Zeros that fill the last frame exactly go unnoticed.
    let file = file(&FRAMES, false);
    let second = 10;
    for (start, kept) in [
        (second, 0),
        (second + 2, 1),
        (second + 7, 1),
        (second + 200, 1),
    ] {
        let mut zeroed = file.clone();
        zeroed[start..].fill(0);
        assert_eq!(
            adts::recover(&zeroed),
            Some(aac(&FRAMES[..kept])),
            "zeros from {start}"
        );
    }
}

#[test]
fn a_frame_unlike_the_first_ends_the_recording() {
    let mut file = file(&FRAMES, false);
    let second = 10;
    for (byte, change) in [
        (1, 0x08),
        (1, 0x06),
        (2, 0x40),
        (2, 0x04),
        (3, 0x40),
        (6, 0x01),
    ] {
        let mut changed = file.clone();
        changed[second + byte] ^= change;
        assert_eq!(
            adts::recover(&changed),
            Some(aac(&FRAMES[..1])),
            "byte {byte}, {change:#x}"
        );
    }
    // A file must start with a header.
    file[1] ^= 0x06; // layer

    assert_eq!(adts::recover(&file), None);
}
