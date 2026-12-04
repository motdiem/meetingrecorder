//! The candidate methods, and how what each leaves is recovered.

use crate::{adts, fmp4, framed, m4a};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// AAC frames from Windows' encoder, each written at once with its length and a checksum.
    OwnFrames,
    /// Media Foundation's fragmented MP4 sink.
    FragmentedMp4,
    /// Media Foundation's ADTS sink.
    Adts,
    /// Media Foundation's MP4 sink, as the engine first used it: the method to improve on.
    Mp4,
}

impl Method {
    pub const ALL: [Self; 4] = [Self::OwnFrames, Self::FragmentedMp4, Self::Adts, Self::Mp4];

    pub fn name(self) -> &'static str {
        match self {
            Self::OwnFrames => "own-frames",
            Self::FragmentedMp4 => "fragmented-mp4",
            Self::Adts => "adts",
            Self::Mp4 => "mp4",
        }
    }

    /// The extension of the files it writes.
    pub fn extension(self) -> &'static str {
        match self {
            Self::OwnFrames => "frames",
            Self::FragmentedMp4 | Self::Mp4 => "m4a",
            Self::Adts => "aac",
        }
    }

    /// An ordinary `.m4a` with the frames that `file` holds, copied and not encoded again, or
    /// why there is none. The MP4 sink's file has nothing to recover them from: it is taken
    /// as it is.
    pub fn recover(self, file: &[u8]) -> Result<Vec<u8>, String> {
        let aac = match self {
            Self::OwnFrames => framed::recover(file),
            Self::FragmentedMp4 => fmp4::recover(file),
            Self::Adts => adts::recover(file),
            Self::Mp4 => return Ok(file.to_vec()),
        };
        let aac = aac.ok_or("has no whole header at its start")?;
        m4a::write(&aac).map_err(|error| format!("cannot be written as an .m4a: {error}"))
    }
}
