//! The own-frames file: AAC frames, each with its length and a checksum, so that whatever
//! survives a crash can be read up to its first damaged frame.
//!
//! The file starts with `MRFRAME1`, the AudioSpecificConfig's length in one byte, and the
//! AudioSpecificConfig. Each frame follows as its length in two bytes, the CRC-32 of those two
//! bytes and the frame in four, and the frame. Numbers are little-endian.

use std::io::{self, Write};

use crate::Aac;

const MAGIC: &[u8; 8] = b"MRFRAME1";
const FRAME_HEADER: usize = 6;

/// Writes each frame with one call to `out`, so that a crash cannot split a frame between a
/// buffer that is lost and a file that is kept.
pub struct Writer<W: Write> {
    out: W,
}

impl<W: Write> Writer<W> {
    pub fn new(mut out: W, config: &[u8]) -> io::Result<Self> {
        let length = u8::try_from(config.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut header = MAGIC.to_vec();
        header.push(length);
        header.extend_from_slice(config);
        out.write_all(&header)?;
        Ok(Self { out })
    }

    /// Fails for an empty frame, which no encoder gives and which zeros would look like.
    pub fn frame(&mut self, frame: &[u8]) -> io::Result<()> {
        let length = u16::try_from(frame.len())
            .ok()
            .filter(|&length| length > 0)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut record = Vec::with_capacity(FRAME_HEADER + frame.len());
        record.extend_from_slice(&length.to_le_bytes());
        record.extend_from_slice(&crc32(&[&length.to_le_bytes(), frame]).to_le_bytes());
        record.extend_from_slice(frame);
        self.out.write_all(&record)
    }
}

/// The frames up to the first that is cut short or damaged. `None` without a whole header.
pub fn recover(file: &[u8]) -> Option<Aac> {
    let rest = file.strip_prefix(MAGIC)?;
    let (&length, rest) = rest.split_first()?;
    let (config, mut rest) = rest.split_at_checked(usize::from(length))?;
    let mut frames = Vec::new();
    while let Some((header, after)) = rest.split_at_checked(FRAME_HEADER) {
        let length = u16::from_le_bytes([header[0], header[1]]);
        let crc = u32::from_le_bytes([header[2], header[3], header[4], header[5]]);
        let Some((frame, after)) = after.split_at_checked(usize::from(length)) else {
            break;
        };
        if length == 0 || crc32(&[&header[..2], frame]) != crc {
            break;
        }
        frames.push(frame.to_vec());
        rest = after;
    }
    Some(Aac {
        config: config.to_vec(),
        frames,
    })
}

/// The CRC-32 of zlib and PNG, over the parts one after another.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0_u32;
    for &byte in parts.iter().flat_map(|part| part.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}
