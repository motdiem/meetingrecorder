//! Writes AAC frames into an ordinary `.m4a`, as ISO/IEC 14496-12 and 14496-14 describe, without
//! decoding them. The index comes before the sound, so that a player can start at once.

use std::io;

use crate::Aac;

/// Samples that each AAC-LC frame decodes to.
pub const FRAME_SAMPLES: u32 = 1_024;

/// The whole file. Fails if the config is not one of AAC's that this understands, or if the
/// recording is too long for 32-bit sizes and times, which take more than 24 hours at 48 kHz.
pub fn write(aac: &Aac) -> io::Result<Vec<u8>> {
    let too_long = || io::Error::from(io::ErrorKind::FileTooLarge);
    let (rate, channels) = rate_and_channels(&aac.config).ok_or(io::ErrorKind::InvalidInput)?;
    let count = u32::try_from(aac.frames.len()).map_err(|_| too_long())?;
    let duration = count.checked_mul(FRAME_SAMPLES).ok_or_else(too_long)?;
    let sizes = aac
        .frames
        .iter()
        .map(|frame| u32::try_from(frame.len()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| too_long())?;
    let data_bytes = sizes
        .iter()
        .try_fold(0_u32, |sum, &size| sum.checked_add(size))
        .and_then(|sum| sum.checked_add(8))
        .ok_or_else(too_long)?;

    let ftyp = boxed(b"ftyp", &[b"M4A ", &0_u32.to_be_bytes(), b"M4A mp42isom"]);
    // The offset of the sound depends on the index's length, but not on its value.
    let index = |offset| moov(aac, rate, channels, duration, &sizes, offset);
    let offset = u32::try_from(ftyp.len() + index(0).len() + 8).map_err(|_| too_long())?;
    let mut file = ftyp;
    file.extend(index(offset));
    file.extend(data_bytes.to_be_bytes());
    file.extend(b"mdat");
    for frame in &aac.frames {
        file.extend_from_slice(frame);
    }
    Ok(file)
}

/// The sample rate and the number of channels of an AudioSpecificConfig.
fn rate_and_channels(config: &[u8]) -> Option<(u32, u16)> {
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let bits = u16::from_be_bytes([*config.first()?, *config.get(1)?]);
    let object_type = bits >> 11;
    let rate = *RATES.get(usize::from(bits >> 7 & 0xF))?;
    let channels = bits >> 3 & 0xF;
    // 31 would extend the object type, and channel configurations above 7 are not counts.
    ((1..31).contains(&object_type) && (1..=7).contains(&channels)).then(|| {
        let channels = if channels == 7 { 8 } else { channels };
        (rate, channels)
    })
}

fn moov(aac: &Aac, rate: u32, channels: u16, duration: u32, sizes: &[u32], offset: u32) -> Vec<u8> {
    let count = u32::try_from(sizes.len()).expect("checked by the caller");
    let unity_matrix: Vec<u8> = [0x0001_0000_u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000]
        .iter()
        .flat_map(|n| n.to_be_bytes())
        .collect();
    let mvhd = full_box(
        b"mvhd",
        0,
        &[
            &[0; 8], // created and modified
            &rate.to_be_bytes(),
            &duration.to_be_bytes(),
            &0x0001_0000_u32.to_be_bytes(), // normal speed
            &0x0100_u16.to_be_bytes(),      // full volume
            &[0; 10],
            &unity_matrix,
            &[0; 24],
            &2_u32.to_be_bytes(), // the next track's number
        ],
    );
    let tkhd = full_box(
        b"tkhd",
        3, // enabled, and part of the presentation
        &[
            &[0; 8],
            &1_u32.to_be_bytes(), // track number
            &[0; 4],
            &duration.to_be_bytes(),
            &[0; 8],
            &[0; 4], // layer and alternate group
            &0x0100_u16.to_be_bytes(),
            &[0; 2],
            &unity_matrix,
            &[0; 8], // no width or height
        ],
    );
    let mdhd = full_box(
        b"mdhd",
        0,
        &[
            &[0; 8],
            &rate.to_be_bytes(),
            &duration.to_be_bytes(),
            &0x55C4_u16.to_be_bytes(), // "und", no language
            &[0; 2],
        ],
    );
    let hdlr = full_box(b"hdlr", 0, &[&[0; 4], b"soun", &[0; 12], b"SoundHandler\0"]);
    let dinf = boxed(
        b"dinf",
        &[&full_box(
            b"dref",
            0,
            &[&1_u32.to_be_bytes(), &full_box(b"url ", 1, &[])],
        )],
    );
    let (stts, stsc) = if count == 0 {
        (
            full_box(b"stts", 0, &[&[0; 4]]),
            full_box(b"stsc", 0, &[&[0; 4]]),
        )
    } else {
        let one = 1_u32.to_be_bytes();
        (
            full_box(
                b"stts",
                0,
                &[&one, &count.to_be_bytes(), &FRAME_SAMPLES.to_be_bytes()],
            ),
            // All the frames are in one chunk.
            full_box(b"stsc", 0, &[&one, &one, &count.to_be_bytes(), &one]),
        )
    };
    let stsz_sizes: Vec<u8> = sizes.iter().flat_map(|size| size.to_be_bytes()).collect();
    let stsz = full_box(b"stsz", 0, &[&[0; 4], &count.to_be_bytes(), &stsz_sizes]);
    let stco = full_box(b"stco", 0, &[&1_u32.to_be_bytes(), &offset.to_be_bytes()]);
    let stbl = boxed(
        b"stbl",
        &[
            &stsd(aac, rate, channels, sizes),
            &stts,
            &stsc,
            &stsz,
            &stco,
        ],
    );
    let smhd = full_box(b"smhd", 0, &[&[0; 4]]);
    let minf = boxed(b"minf", &[&smhd, &dinf, &stbl]);
    let mdia = boxed(b"mdia", &[&mdhd, &hdlr, &minf]);
    let trak = boxed(b"trak", &[&tkhd, &mdia]);
    boxed(b"moov", &[&mvhd, &trak])
}

fn stsd(aac: &Aac, rate: u32, channels: u16, sizes: &[u32]) -> Vec<u8> {
    let largest = sizes.iter().copied().max().unwrap_or(0);
    let total: u64 = sizes.iter().map(|&size| u64::from(size)).sum();
    let frames_per_second = f64::from(rate) / f64::from(FRAME_SAMPLES);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "AAC's bit rates are far below 2^32"
    )]
    let bit_rate = |bytes_per_frame: f64| (bytes_per_frame * 8.0 * frames_per_second) as u32;
    let average = bit_rate(total as f64 / sizes.len().max(1) as f64);
    let decoder_config = descriptor(
        0x04,
        &[
            &[0x40], // MPEG-4 audio
            &[0x15], // an audio stream
            &largest.to_be_bytes()[1..],
            &bit_rate(f64::from(largest)).to_be_bytes(),
            &average.to_be_bytes(),
            &descriptor(0x05, &[&aac.config]),
        ],
    );
    let sync_layer = descriptor(0x06, &[&[0x02]]); // as MP4 files require
    let es = descriptor(0x03, &[&[0; 3], &decoder_config, &sync_layer]);
    let esds = full_box(b"esds", 0, &[&es]);
    // 16.16 fixed point, which cannot hold rates from 65,536. Readers take the rate from the
    // config.
    let rate_16_16 = u32::try_from(u64::from(rate) << 16).unwrap_or(0);
    let mp4a = boxed(
        b"mp4a",
        &[
            &[0; 6],
            &1_u16.to_be_bytes(), // the first data reference: this file
            &[0; 8],
            &channels.to_be_bytes(),
            &16_u16.to_be_bytes(), // bits per sample
            &[0; 4],
            &rate_16_16.to_be_bytes(),
            &esds,
        ],
    );
    full_box(b"stsd", 0, &[&1_u32.to_be_bytes(), &mp4a])
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut out = u32::try_from(length)
        .expect("only the sound can be that long, and it is not boxed here")
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(kind);
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// A box with a version, always 0, and flags.
fn full_box(kind: &[u8; 4], flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let header = flags.to_be_bytes();
    let mut all = vec![&header[..]];
    all.extend_from_slice(parts);
    boxed(kind, &all)
}

/// An MPEG-4 descriptor, with its length in one byte.
fn descriptor(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![
        tag,
        u8::try_from(length).expect("the descriptors here are short"),
    ];
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}
