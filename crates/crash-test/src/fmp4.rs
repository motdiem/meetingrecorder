//! Recovers the AAC frames of a fragmented MP4 file, as ISO/IEC 14496-12 describes it: a movie
//! box that describes the track, then fragments, each a `moof` box that says where its frames
//! are and an `mdat` box that holds them.

use std::ops::Range;

use crate::Aac;

/// The frames of the first AAC track, from each fragment up to the first that is cut short or
/// damaged. A fragment counts only if the next box starts after it, or the file ends with it:
/// without a checksum, zeros in a fragment cannot be told from sound. `None` without a whole
/// movie box that describes an AAC track.
pub fn recover(file: &[u8]) -> Option<Aac> {
    let mut track = None;
    let mut frames = Vec::new();
    // The frames of the last fragment, until what follows shows that it is whole.
    let mut pending: Option<Vec<Range<usize>>> = None;
    let mut at = 0;
    loop {
        let rest = &file[at..];
        if !starts_a_box(rest) {
            break;
        }
        // Everything before a box, or the end of the file, is whole.
        if let Some(ranges) = pending.take_if(|ranges| ranges.iter().all(|r| r.end <= at)) {
            frames.extend(ranges.into_iter().map(|range| file[range].to_vec()));
        }
        let Some((kind, body, length)) = read_box(rest) else {
            break;
        };
        match (kind, &track) {
            (b"moov", None) => track = Some(Track::read(body)?),
            (b"moof", Some(track)) => {
                // A fragment whose frames are not where it says.
                if pending.is_some() {
                    break;
                }
                let Some(ranges) = track.frames_in(body, at) else {
                    break;
                };
                pending = Some(ranges);
            }
            _ => {}
        }
        at += length;
    }
    Some(Aac {
        config: track?.config,
        frames,
    })
}

/// What the movie box says of the first AAC track.
struct Track {
    id: u32,
    config: Vec<u8>,
    /// The length of a frame, unless a fragment says otherwise.
    default_size: Option<u32>,
}

impl Track {
    fn read(moov: &[u8]) -> Option<Self> {
        let mut track = children(moov)
            .filter(|(kind, _)| *kind == b"trak")
            .find_map(|(_, trak)| {
                let tkhd = child(trak, b"tkhd")?;
                // Version 1 has 64-bit times before the track's number.
                let id_at = if *tkhd.first()? == 1 { 20 } else { 12 };
                let id = read_u32(tkhd, id_at)?;
                let stsd = descend(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
                let mp4a = child(stsd.get(8..)?, b"mp4a")?;
                // The sample entry's fields come before its boxes, more of them in QuickTime's
                // later versions.
                let boxes_at = match read_u16(mp4a, 8)? {
                    0 => 28,
                    1 => 44,
                    2 => 64,
                    _ => return None,
                };
                let esds = child(mp4a.get(boxes_at..)?, b"esds")?;
                let config = decoder_config(esds.get(4..)?)?;
                Some(Self {
                    id,
                    config,
                    default_size: None,
                })
            })?;
        let trex = descend(moov, &[b"mvex"])
            .into_iter()
            .flat_map(children)
            .filter(|(kind, _)| *kind == b"trex")
            .find(|(_, trex)| read_u32(trex, 4) == Some(track.id));
        if let Some((_, trex)) = trex {
            track.default_size = read_u32(trex, 16);
        }
        Some(track)
    }

    /// Where the fragment at `at` in the file has this track's frames. `None` if it cannot say.
    fn frames_in(&self, moof: &[u8], at: usize) -> Option<Vec<Range<usize>>> {
        let mut ranges = Vec::new();
        for (_, traf) in children(moof).filter(|(kind, _)| *kind == b"traf") {
            let tfhd = child(traf, b"tfhd")?;
            let flags = read_u32(tfhd, 0)?;
            if read_u32(tfhd, 4)? != self.id {
                continue;
            }
            let mut field = 8;
            let mut next = |present: bool, width: usize| {
                let start = field;
                field += if present { width } else { 0 };
                present.then_some(start)
            };
            let base = match next(flags & 0x01 != 0, 8) {
                Some(offset) => usize::try_from(read_u64(tfhd, offset)?).ok()?,
                // Also where the standard counts from for the first track's run without
                // `default-base-is-moof`: a later one would count from the end of the one
                // before, which the files read here do not have.
                None => at,
            };
            next(flags & 0x02 != 0, 4); // sample description
            next(flags & 0x08 != 0, 4); // duration
            let default_size = match next(flags & 0x10 != 0, 4) {
                Some(offset) => Some(read_u32(tfhd, offset)?),
                None => self.default_size,
            };
            let mut data = base;
            for (_, trun) in children(traf).filter(|(kind, _)| *kind == b"trun") {
                let flags = read_u32(trun, 0)?;
                let count = read_u32(trun, 4)?;
                let mut field = 8;
                if flags & 0x01 != 0 {
                    let offset = i32::from_be_bytes(trun.get(8..12)?.try_into().ok()?);
                    data = base.checked_add_signed(isize::try_from(offset).ok()?)?;
                    field += 4;
                }
                if flags & 0x04 != 0 {
                    field += 4; // the first frame's flags
                }
                let fields = [0x100, 0x200, 0x400, 0x800].map(|flag| flags & flag != 0);
                let per_frame = 4 * fields.iter().filter(|&&present| present).count();
                for n in 0..usize::try_from(count).ok()? {
                    let size = if fields[1] {
                        // The size comes after the duration, when there is one.
                        let at = field + n * per_frame + if fields[0] { 4 } else { 0 };
                        read_u32(trun, at)?
                    } else {
                        default_size?
                    };
                    let end = data.checked_add(usize::try_from(size).ok()?)?;
                    ranges.push(data..end);
                    data = end;
                }
            }
        }
        Some(ranges)
    }
}

/// The AudioSpecificConfig in the descriptors of an `esds` box, without its version and flags.
fn decoder_config(descriptors: &[u8]) -> Option<Vec<u8>> {
    let es = descriptor(descriptors, 0x03)?;
    let flags = *es.get(2)?;
    let mut skip = 3;
    if flags & 0x80 != 0 {
        skip += 2; // the stream it depends on
    }
    if flags & 0x40 != 0 {
        skip += 1 + usize::from(*es.get(skip)?); // a URL
    }
    if flags & 0x20 != 0 {
        skip += 2; // the stream of its clock
    }
    let decoder = descriptor(es.get(skip..)?, 0x04)?;
    Some(descriptor(decoder.get(13..)?, 0x05)?.to_vec())
}

/// The body of the first descriptor with this tag, among those that follow one another.
fn descriptor(mut bytes: &[u8], tag: u8) -> Option<&[u8]> {
    loop {
        let (&found, rest) = bytes.split_first()?;
        // The length has seven bits in each of up to four bytes, the last without the top bit.
        let mut length = 0;
        let mut used = 0;
        loop {
            let byte = *rest.get(used)?;
            length = length << 7 | usize::from(byte & 0x7F);
            used += 1;
            if byte & 0x80 == 0 {
                break;
            }
            if used == 4 {
                return None;
            }
        }
        let (body, after) = rest.get(used..)?.split_at_checked(length)?;
        if found == tag {
            return Some(body);
        }
        bytes = after;
    }
}

/// The type, body and whole length of the box at the start of `bytes`, if it is all there.
fn read_box(bytes: &[u8]) -> Option<(&[u8; 4], &[u8], usize)> {
    let kind: &[u8; 4] = bytes.get(4..8)?.try_into().ok()?;
    let (header, length) = match read_u32(bytes, 0)? {
        1 => (16, usize::try_from(read_u64(bytes, 8)?).ok()?),
        length => (8, usize::try_from(length).ok()?),
    };
    // A length of 0 would mean "to the end of the file", which zeros also look like.
    if length < header {
        return None;
    }
    Some((kind, bytes.get(header..length)?, length))
}

/// Whether `bytes` are empty or start as a box does, as far as they go: a length that can be
/// one, then a type of letters, digits or spaces.
fn starts_a_box(bytes: &[u8]) -> bool {
    let length_fits = read_u32(bytes, 0).is_none_or(|length| length == 1 || length >= 8);
    let type_fits = bytes
        .iter()
        .skip(4)
        .take(4)
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b' ');
    length_fits && type_fits
}

/// The boxes in `bytes`, up to the first that is not all there.
fn children(mut bytes: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (kind, body, length) = read_box(bytes)?;
        bytes = &bytes[length..];
        Some((kind, body))
    })
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    children(bytes)
        .find(|(found, _)| *found == kind)
        .map(|(_, body)| body)
}

fn descend<'a>(mut bytes: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    for kind in path {
        bytes = child(bytes, kind)?;
    }
    Some(bytes)
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}
