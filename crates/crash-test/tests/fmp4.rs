//! Recovers the frames of fragmented MP4 files, whole, cut short, and with a damaged end. The
//! files are built here as ISO/IEC 14496-12 lays them out, in the ways a writer may choose.
#![expect(
    clippy::cast_possible_truncation,
    reason = "the test files are far smaller than 4 GiB"
)]

use crash_test::{Aac, fmp4};

/// AAC-LC, 48 kHz, mono.
const CONFIG: [u8; 2] = [0x11, 0x88];

const FRAGMENTS: [&[&[u8]]; 3] = [
    &[&[1, 2, 3], &[4; 300]],
    &[&[5; 20]],
    &[&[6; 7], &[7; 8], &[8; 9]],
];

/// How a writer says where each fragment's frames are and how long they are.
#[derive(Clone, Copy, Debug)]
enum Style {
    /// From the start of the fragment, with each frame's length in the fragment.
    FromFragment,
    /// From the start of the file, with no offset in the run.
    FromFile,
    /// Where a fragment with no offset starts, with one length for the fragment, in its header.
    OneLength,
}

const STYLES: [Style; 3] = [Style::FromFragment, Style::FromFile, Style::OneLength];

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
}

fn full(kind: &[u8; 4], flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let flags = flags.to_be_bytes();
    boxed(kind, &[&[&flags[..]], parts].concat())
}

fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// The movie box, for track 2, with an esds whose descriptors use the long form of lengths.
fn moov() -> Vec<u8> {
    let dsi = [&[0x05, 0x80, 0x80, 0x80, 2][..], &CONFIG].concat();
    let decoder = [
        &[0x04, 0x80, 0x80, 0x80, 13 + 7][..],
        &[0x40, 0x15],
        &[0; 11],
        &dsi,
    ]
    .concat();
    let es = [
        &[0x03, 0x80, 0x80, 0x80, 3 + 25 + 3][..],
        &[0, 1, 0],
        &decoder,
        &[0x06, 1, 2],
    ]
    .concat();
    let mp4a = boxed(
        b"mp4a",
        &[
            &[0; 6],
            &[0, 1],
            &[0; 8],
            &[0, 1, 0, 16],
            &[0; 4],
            &u32s(&[48_000 << 16]),
            &full(b"esds", 0, &[&es]),
        ],
    );
    let stsd = full(b"stsd", 0, &[&u32s(&[1]), &mp4a]);
    let empty = |kind| full(kind, 0, &[&u32s(&[0])]);
    let stbl = boxed(
        b"stbl",
        &[
            &stsd,
            &empty(b"stts"),
            &empty(b"stsc"),
            &full(b"stsz", 0, &[&u32s(&[0, 0])]),
            &empty(b"stco"),
        ],
    );
    let hdlr = full(b"hdlr", 0, &[&[0; 4], b"soun", &[0; 12], b"\0"]);
    let mdia = boxed(
        b"mdia",
        &[
            &full(b"mdhd", 0, &[&u32s(&[0, 0, 48_000, 0, 0])]),
            &hdlr,
            &boxed(b"minf", &[&stbl]),
        ],
    );
    let tkhd = full(b"tkhd", 3, &[&u32s(&[0, 0, 2, 0, 0]), &[0; 60]]);
    let trex = full(b"trex", 0, &[&u32s(&[2, 1, 1_024, 300, 0])]);
    boxed(
        b"moov",
        &[
            &full(b"mvhd", 0, &[&[0; 96]]),
            &boxed(b"trak", &[&tkhd, &mdia]),
            &boxed(b"mvex", &[&trex]),
        ],
    )
}

/// A fragment, moof then mdat, that starts at `at` in the file.
fn fragment(frames: &[&[u8]], number: u32, at: usize, style: Style) -> Vec<u8> {
    let count = frames.len() as u32;
    let sizes: Vec<u32> = frames.iter().map(|f| f.len() as u32).collect();
    let data = frames.concat();
    let moof = |data_offset: u32| {
        let (tfhd, trun) = match style {
            Style::FromFragment => (
                full(b"tfhd", 0x2_0000, &[&u32s(&[2])]),
                full(
                    b"trun",
                    0x201,
                    &[&u32s(&[count, data_offset]), &u32s(&sizes)],
                ),
            ),
            Style::FromFile => (
                full(
                    b"tfhd",
                    0x01,
                    &[
                        &u32s(&[2]),
                        &((at + data_offset as usize) as u64).to_be_bytes(),
                    ],
                ),
                full(b"trun", 0x200, &[&u32s(&[count]), &u32s(&sizes)]),
            ),
            // Only the shortest frame's length: the others are cut, which the reader cannot know.
            Style::OneLength => (
                full(b"tfhd", 0x18, &[&u32s(&[2, 1_024, sizes[0]])]),
                full(b"trun", 0x01, &[&u32s(&[count, data_offset])]),
            ),
        };
        // A run for another track, which the reader must leave out. It comes after, because the
        // standard counts a later run with no offset from where the one before it ends.
        let other = boxed(
            b"traf",
            &[
                &full(b"tfhd", 0x2_0000, &[&u32s(&[9])]),
                &full(b"trun", 0x201, &[&u32s(&[1, 0, 1])]),
            ],
        );
        let tfdt = full(b"tfdt", 0, &[&u32s(&[number * 1_024])]);
        boxed(
            b"moof",
            &[
                &full(b"mfhd", 0, &[&u32s(&[number])]),
                &boxed(b"traf", &[&tfhd, &tfdt, &trun]),
                &other,
            ],
        )
    };
    let length = moof(0).len() as u32;
    [moof(length + 8), boxed(b"mdat", &[&data])].concat()
}

/// The file, and where each fragment ends.
fn file(style: Style) -> (Vec<u8>, Vec<usize>) {
    let mut file = [boxed(b"ftyp", &[b"iso6", &[0; 4], b"iso6mp41"]), moov()].concat();
    let mut ends = Vec::new();
    for (number, frames) in FRAGMENTS.iter().enumerate() {
        let frames: Vec<&[u8]> = match style {
            Style::OneLength => frames
                .iter()
                .map(|f| &f[..frames.iter().map(|f| f.len()).min().unwrap()])
                .collect(),
            _ => frames.to_vec(),
        };
        file.extend(fragment(&frames, number as u32 + 1, file.len(), style));
        ends.push(file.len());
        if number == 0 {
            file.extend(boxed(b"free", &[&[0; 5]]));
        }
    }
    (file, ends)
}

fn frames(style: Style, fragments: usize) -> Vec<Vec<u8>> {
    let all = FRAGMENTS[..fragments].iter().flat_map(|frames| {
        let shortest = frames.iter().map(|f| f.len()).min().unwrap();
        frames.iter().map(move |frame| match style {
            Style::OneLength => frame[..shortest].to_vec(),
            _ => frame.to_vec(),
        })
    });
    all.collect()
}

fn aac(style: Style, fragments: usize) -> Aac {
    Aac {
        config: CONFIG.to_vec(),
        frames: frames(style, fragments),
    }
}

#[test]
fn a_whole_file_is_recovered_whole() {
    for style in STYLES {
        let (mut file, _) = file(style);
        assert_eq!(fmp4::recover(&file), Some(aac(style, 3)), "{style:?}");
        // What a writer adds when it finishes.
        file.extend(full(b"mfra", 0, &[&[0; 8]]));
        assert_eq!(
            fmp4::recover(&file),
            Some(aac(style, 3)),
            "{style:?}, finished"
        );
    }
}

#[test]
fn a_file_cut_anywhere_keeps_every_fragment_before_the_cut() {
    for style in STYLES {
        let (file, ends) = file(style);
        let moov_end = 24 + moov().len();
        for cut in 0..=file.len() {
            let kept = ends.iter().filter(|&&end| end <= cut).count();
            let expected = (cut >= moov_end).then(|| aac(style, kept));
            assert_eq!(
                fmp4::recover(&file[..cut]),
                expected,
                "{style:?}, cut at {cut}"
            );
        }
    }
}

#[test]
fn zeros_end_the_recording_and_take_the_fragment_before_them() {
    // With no checksum, zeros in a fragment cannot be told from sound, so a fragment counts only
    // once the next box starts.
    for style in STYLES {
        let (file, ends) = file(style);
        let free_end = ends[0] + 13;
        for (start, kept) in [
            (ends[0], 0),
            (free_end, 1),
            (free_end + 9, 1),
            (ends[1] - 3, 1),
            (ends[1] + 4, 1),
            (ends[1] + 8, 2),
        ] {
            let mut zeroed = file.clone();
            zeroed[start..].fill(0);
            assert_eq!(
                fmp4::recover(&zeroed),
                Some(aac(style, kept)),
                "{style:?}, zeros from {start}"
            );
        }
    }
}

#[test]
fn a_file_without_a_movie_box_has_nothing() {
    let (file, _) = file(Style::FromFragment);
    let moov_start = 24;
    let moov_end = moov_start + moov().len();
    let without = [&file[..moov_start], &file[moov_end..]].concat();
    assert_eq!(fmp4::recover(&without), None);
}
