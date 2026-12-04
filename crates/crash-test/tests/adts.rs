//! Recovers the frames of ADTS files, whole, cut short, and with a damaged end.

use crash_test::{Aac, adts};

/// An ADTS header for AAC-LC at 48 kHz in mono, as ISO/IEC 13818-7 lays it out.
fn header(payload: usize, with_crc: bool) -> Vec<u8> {
    let length = payload + if with_crc { 9 } else { 7 };
    let mut bits: u64 = 0xFFF; // sync
    bits <<= 1; // MPEG-4
    bits <<= 2; // layer
    bits = bits << 1 | u64::from(!with_crc); // protection absent
    bits = bits << 2 | 1; // profile: object type 2, LC
    bits = bits << 4 | 3; // 48 kHz
    bits <<= 1;
    bits = bits << 3 | 1; // mono
    bits <<= 4; // original, home, and the copyright bits
    bits = bits << 13 | length as u64;
    bits = bits << 11 | 0x7FF; // variable bit rate
    bits <<= 2; // one raw data block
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
    // A 301-byte frame of AAC-LC at 48 kHz in mono, as FFmpeg 8 writes it.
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

#[test]
fn a_header_needs_a_known_rate_a_channel_count_and_some_sound() {
    let mut file = file(&FRAMES, false);
    let header = |file: &[u8]| adts::recover(file).map(|aac| aac.config);
    // The last of the 13 rates, 7.35 kHz, and the three after it, which mean nothing or are
    // given elsewhere.
    for (index, valid) in [(12, true), (13, false), (14, false), (15, false)] {
        let mut changed = file.clone();
        changed[2] = changed[2] & !0x3C | index << 2;
        assert_eq!(header(&changed).is_some(), valid, "rate {index}");
    }
    // Channels 0 means that a program config element says how many, which this does not read.
    for (channels, valid) in [(0, false), (1, true), (7, true)] {
        let mut changed = file.clone();
        changed[3] = changed[3] & 0x3F | (channels & 3) << 6;
        changed[2] = changed[2] & !1 | channels >> 2;
        assert_eq!(header(&changed).is_some(), valid, "channels {channels}");
    }
    // A frame with no sound, only its header: a length of 7, then 8. The length's lowest three
    // bits are the top of byte 5, and the eight above them are byte 4.
    file[4] = 0;
    file[5] = file[5] & 0x1F | 7 << 5;
    assert_eq!(header(&file), None);
    file[4] = 1;
    file[5] &= 0x1F;
    assert!(header(&file).is_some());
}

#[test]
fn what_follows_a_frame_must_start_as_a_header() {
    let mut file = file(&FRAMES[..1], false);
    for (after, kept) in [([0xFF, 0xF1], 1), ([0xFF, 0x0F], 0), ([0x0F, 0xF1], 0)] {
        let mut followed = file.clone();
        followed.extend(after);
        assert_eq!(
            adts::recover(&followed),
            Some(aac(&FRAMES[..kept])),
            "{after:x?}"
        );
    }
    file.push(0xFE);
    assert_eq!(adts::recover(&file), Some(aac(&[])));
}
