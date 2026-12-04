//! Recovers the frames of an ADTS file, the format of ISO/IEC 13818-7 in which each AAC frame
//! has a header with its length.

use crate::Aac;

/// The frames up to the first that is cut short or unlike the first. A frame counts only if the
/// next header starts after it, or the file ends with it: without a checksum, zeros in a frame
/// cannot be told from sound. `None` if the file does not start with a header.
pub fn recover(file: &[u8]) -> Option<Aac> {
    let first = Header::read(file)?;
    let mut frames = Vec::new();
    let mut rest = file;
    while let Some(header) = Header::read(rest).filter(|header| header.same_stream(&first)) {
        let Some((frame, after)) = rest.split_at_checked(header.length) else {
            break;
        };
        if !starts_a_header(after) {
            break;
        }
        frames.push(frame[header.header_length..].to_vec());
        rest = after;
    }
    Some(Aac {
        config: first.config.to_vec(),
        frames,
    })
}

struct Header {
    /// The AudioSpecificConfig of ISO/IEC 14496-3 that the header describes.
    config: [u8; 2],
    /// 1 for MPEG-2, 0 for MPEG-4.
    version: u64,
    header_length: usize,
    /// Of the whole frame, header included.
    length: usize,
}

impl Header {
    fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; 7] = bytes.first_chunk()?;
        let bits = u64::from_be_bytes([
            0, bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6],
        ]);
        let field = |end: u32, width: u32| (bits >> (56 - end)) & ((1 << width) - 1);
        let object_type = field(18, 2) + 1;
        let rate_index = field(22, 4);
        let channels = field(26, 3);
        let header_length = if field(16, 1) == 1 { 7 } else { 9 };
        let length = usize::try_from(field(43, 13)).ok()?;
        let one_block = field(56, 2) == 0;
        let valid = field(12, 12) == 0xFFF
            && field(15, 2) == 0 // layer
            && rate_index < 13
            && channels > 0
            && one_block
            && length > header_length;
        let config = u16::try_from(object_type << 11 | rate_index << 7 | channels << 3).ok()?;
        valid.then(|| Self {
            config: config.to_be_bytes(),
            version: field(13, 1),
            header_length,
            length,
        })
    }

    fn same_stream(&self, other: &Self) -> bool {
        self.config == other.config
            && self.version == other.version
            && self.header_length == other.header_length
    }
}

/// Whether `bytes` are empty or start as a header does, as far as they go.
fn starts_a_header(bytes: &[u8]) -> bool {
    match bytes {
        [] => true,
        [first] => *first == 0xFF,
        [first, second, ..] => *first == 0xFF && second & 0xF0 == 0xF0,
    }
}
