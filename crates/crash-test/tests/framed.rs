//! Writes own-frames files and recovers them whole, cut short, and with a damaged end.

use crash_test::{Aac, framed};

/// AAC-LC, 48 kHz, mono.
const CONFIG: [u8; 2] = [0x11, 0x88];

fn write(frames: &[&[u8]]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut writer = framed::Writer::new(&mut file, &CONFIG).unwrap();
    for frame in frames {
        writer.frame(frame).unwrap();
    }
    file
}

fn aac(frames: &[&[u8]]) -> Aac {
    Aac {
        config: CONFIG.to_vec(),
        frames: frames.iter().map(|f| f.to_vec()).collect(),
    }
}

#[test]
fn the_file_is_a_header_then_each_frame_with_its_length_and_checksum() {
    let file = write(&[&[1, 2, 3], &[0xAA, 0xAA]]);
    let mut expected = b"MRFRAME1".to_vec();
    expected.extend([2, 0x11, 0x88]);
    // CRC-32 of the length and the frame, from Python's zlib.crc32.
    expected.extend([3, 0, 0xC2, 0xD4, 0x7F, 0x2B, 1, 2, 3]);
    expected.extend([2, 0, 0x02, 0x09, 0xA6, 0xE9, 0xAA, 0xAA]);
    assert_eq!(file, expected);
}

#[test]
fn a_whole_file_is_recovered_whole() {
    let frames: [&[u8]; 3] = [&[1, 2, 3], &[4; 300], &[5]];
    assert_eq!(framed::recover(&write(&frames)), Some(aac(&frames)));
}

#[test]
fn a_file_cut_anywhere_keeps_every_frame_before_the_cut() {
    let frames: [&[u8]; 3] = [&[1, 2, 3], &[4; 300], &[5]];
    let file = write(&frames);
    let ends = [11, 11 + 9, 11 + 9 + 306, file.len()];
    for cut in 11..=file.len() {
        let kept = ends.iter().take_while(|&&end| end <= cut).count() - 1;
        assert_eq!(
            framed::recover(&file[..cut]),
            Some(aac(&frames[..kept])),
            "cut at {cut}"
        );
    }
}

#[test]
fn a_file_without_its_whole_header_has_nothing() {
    let file = write(&[&[1, 2, 3]]);
    for cut in 0..11 {
        assert_eq!(framed::recover(&file[..cut]), None, "cut at {cut}");
    }
    let mut other = file.clone();
    other[0] = b'X';
    assert_eq!(framed::recover(&other), None);
}

#[test]
fn zeros_after_a_frame_end_the_recording() {
    // What a power cut can leave: the file's length was saved but not its last data.
    let frames: [&[u8]; 2] = [&[1, 2, 3], &[4; 300]];
    let mut file = write(&frames);
    let second = 11 + 9;
    for start in [second, second + 1, second + 6, file.len() - 1] {
        file[start..].fill(0);
        assert_eq!(
            framed::recover(&file),
            Some(aac(&frames[..1])),
            "zeros from {start}"
        );
    }
}

#[test]
fn a_damaged_frame_ends_the_recording() {
    let frames: [&[u8]; 3] = [&[1, 2, 3], &[4; 300], &[5]];
    let file = write(&frames);
    for at in 11 + 9..11 + 9 + 306 {
        let mut damaged = file.clone();
        damaged[at] ^= 0x10;
        assert_eq!(
            framed::recover(&damaged),
            Some(aac(&frames[..1])),
            "damage at {at}"
        );
    }
}

#[test]
fn an_empty_frame_is_refused() {
    let mut file = Vec::new();
    let mut writer = framed::Writer::new(&mut file, &CONFIG).unwrap();
    assert!(writer.frame(&[]).is_err());
    writer.frame(&[7]).unwrap();
    assert_eq!(framed::recover(&file), Some(aac(&[&[7]])));
}

#[test]
fn a_config_has_at_most_255_bytes() {
    let mut file = Vec::new();
    framed::Writer::new(&mut file, &[0x11; 255]).unwrap();
    assert_eq!(framed::recover(&file).unwrap().config, vec![0x11; 255]);
    assert!(framed::Writer::new(Vec::new(), &[0x11; 256]).is_err());
}

#[test]
fn a_frame_has_at_most_65_535_bytes() {
    let mut file = Vec::new();
    let mut writer = framed::Writer::new(&mut file, &CONFIG).unwrap();
    assert!(writer.frame(&[7; 65_536]).is_err());
    writer.frame(&[7; 65_535]).unwrap();
    assert_eq!(framed::recover(&file), Some(aac(&[&[7; 65_535]])));
}
