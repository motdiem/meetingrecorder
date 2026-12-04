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

/// The length of every frame of the track, unless a fragment says otherwise.
const MOVIE_LENGTH: usize = 3;

/// How a writer says where each fragment's frames are and how long they are, and how it
/// describes the track.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    /// From the start of the fragment, with each frame's length in the run, among other fields
    /// that change from one fragment to the next.
    FromFragment,
    /// From the start of the file, with no offset in the run, and a 64-bit box length. The
    /// track is described with every optional field, and some lengths take two bytes.
    FromFile,
    /// Where a fragment with no offset starts, with one length for each fragment, among other
    /// fields that change from one fragment to the next.
    OneLength,
    /// With one length for every frame, in the movie box.
    MovieLength,
}

const STYLES: [Style; 4] = [
    Style::FromFragment,
    Style::FromFile,
    Style::OneLength,
    Style::MovieLength,
];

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

/// An MPEG-4 descriptor. Its length has seven bits a byte, the top bit set on all but the last,
/// in four bytes if `long`, and in as few as it needs otherwise.
fn descriptor(tag: u8, body: &[u8], long: bool) -> Vec<u8> {
    let mut length = vec![(body.len() & 0x7F) as u8];
    let mut rest = body.len() >> 7;
    while rest > 0 || (long && length.len() < 4) {
        length.insert(0, 0x80 | (rest & 0x7F) as u8);
        rest >>= 7;
    }
    [&[tag][..], &length, body].concat()
}

fn moov(style: Style) -> Vec<u8> {
    let long = style == Style::FromFragment;
    let decoder = descriptor(
        0x04,
        &[
            &[0x40, 0x15][..],
            &[0; 11],
            &descriptor(0x05, &CONFIG, long),
        ]
        .concat(),
        long,
    );
    let es_fields: Vec<u8> = match style {
        // Another stream that this one depends on, a URL, the stream of its clock, and a
        // descriptor that the reader does not know, longer than one byte can say.
        Style::FromFile => [
            &[0, 1, 0xE0, 0, 7, 1, b'a', 0, 9][..],
            &descriptor(0x13, &[0x04; 200], false),
        ]
        .concat(),
        _ => vec![0, 1, 0],
    };
    let es = descriptor(
        0x03,
        &[&es_fields[..], &decoder, &descriptor(0x06, &[2], long)].concat(),
        long,
    );
    // The sound description of QuickTime's version 1 has 16 more bytes, and version 2 has 36.
    let (version, more) = match style {
        Style::FromFile => (1, 16),
        Style::OneLength => (2, 36),
        _ => (0, 0),
    };
    let mp4a = boxed(
        b"mp4a",
        &[
            &[0; 6],
            &[0, 1],
            &[0, version, 0, 0, 0, 0, 0, 0],
            &[0, 1, 0, 16],
            &[0; 4],
            &u32s(&[48_000 << 16]),
            &vec![0; more],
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
    // Another track's first, which the reader must leave out.
    let trex = |track, size| full(b"trex", 0, &[&u32s(&[track, 1, 1_024, size, 0])]);
    boxed(
        b"moov",
        &[
            &full(b"mvhd", 0, &[&[0; 96]]),
            &boxed(b"trak", &[&tkhd, &mdia]),
            &boxed(b"mvex", &[&trex(9, 5), &trex(2, MOVIE_LENGTH as u32)]),
        ],
    )
}

/// What `style` keeps of `frames`, which are those of one fragment.
fn as_written(frames: &[&[u8]], style: Style) -> Vec<Vec<u8>> {
    let shortest = frames.iter().map(|f| f.len()).min().unwrap();
    let length = match style {
        Style::OneLength => shortest,
        Style::MovieLength => MOVIE_LENGTH,
        _ => usize::MAX,
    };
    frames
        .iter()
        .map(|frame| frame[..length.min(frame.len())].to_vec())
        .collect()
}

/// A fragment, moof then mdat, that starts at `at` in the file.
fn fragment(frames: &[Vec<u8>], number: u32, at: usize, style: Style) -> Vec<u8> {
    let count = frames.len() as u32;
    let sizes: Vec<u32> = frames.iter().map(|f| f.len() as u32).collect();
    let data = frames.concat();
    let big_mdat = style == Style::FromFile && number == 2;
    let mdat_header = if big_mdat { 16 } else { 8 };
    let moof = |data_offset: u32| {
        let (tfhd, trun) = match style {
            Style::FromFragment => {
                // Each frame's length, alone, after its duration, or before its flags and its
                // time offset; and the first frame's flags.
                let (flags, per_frame): (u32, Vec<u32>) = match number {
                    1 => (0x201, sizes.clone()),
                    2 => (0x305, sizes.iter().flat_map(|&s| [1_024, s]).collect()),
                    _ => (0xE01, sizes.iter().flat_map(|&s| [s, 0, 0]).collect()),
                };
                let first_flags: &[u32] = if flags & 0x04 != 0 { &[0] } else { &[] };
                (
                    full(b"tfhd", 0x2_0000, &[&u32s(&[2])]),
                    full(
                        b"trun",
                        flags,
                        &[
                            &u32s(&[count, data_offset]),
                            &u32s(first_flags),
                            &u32s(&per_frame),
                        ],
                    ),
                )
            }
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
            Style::OneLength => {
                // The length alone, or after a sample description and a duration.
                let tfhd = match number {
                    2 => full(b"tfhd", 0x1A, &[&u32s(&[2, 1, 1_024, sizes[0]])]),
                    _ => full(b"tfhd", 0x2_0010, &[&u32s(&[2, sizes[0]])]),
                };
                (tfhd, full(b"trun", 0x01, &[&u32s(&[count, data_offset])]))
            }
            Style::MovieLength => (
                full(b"tfhd", 0x2_0000, &[&u32s(&[2])]),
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
    let mdat = if big_mdat {
        [
            &u32s(&[1])[..],
            b"mdat",
            &(data.len() as u64 + 16).to_be_bytes(),
            &data,
        ]
        .concat()
    } else {
        boxed(b"mdat", &[&data])
    };
    [moof(length + mdat_header), mdat].concat()
}

/// The file, and where each fragment ends.
fn file(style: Style) -> (Vec<u8>, Vec<usize>) {
    let mut file = [
        boxed(b"ftyp", &[b"iso6", &[0; 4], b"iso6mp41"]),
        moov(style),
    ]
    .concat();
    let mut ends = Vec::new();
    for (number, frames) in FRAGMENTS.iter().enumerate() {
        let frames = as_written(frames, style);
        file.extend(fragment(&frames, number as u32 + 1, file.len(), style));
        ends.push(file.len());
        match number {
            0 => file.extend(boxed(b"free", &[&[0; 5]])),
            1 => file.extend(boxed(b"free", &[])),
            _ => {}
        }
    }
    (file, ends)
}

fn aac(style: Style, fragments: usize) -> Aac {
    Aac {
        config: CONFIG.to_vec(),
        frames: FRAGMENTS[..fragments]
            .iter()
            .flat_map(|frames| as_written(frames, style))
            .collect(),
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
        let moov_end = 24 + moov(style).len();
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
    let moov_end = moov_start + moov(Style::FromFragment).len();
    let without = [&file[..moov_start], &file[moov_end..]].concat();
    assert_eq!(fmp4::recover(&without), None);
}

#[test]
fn a_sound_description_of_another_version_has_nothing() {
    let (mut file, _) = file(Style::FromFragment);
    // After the box's length and type, 6 reserved bytes and the data reference.
    let version = file.windows(4).position(|w| w == b"mp4a").unwrap() + 4 + 8;
    file[version + 1] = 3;
    assert_eq!(fmp4::recover(&file), None);
}
