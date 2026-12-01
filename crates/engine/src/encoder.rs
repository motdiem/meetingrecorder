use std::path::Path;

/// Samples per second expected by [`Encoder::write`].
pub const SAMPLE_RATE: u32 = 48_000;

/// Why a recording could not be encoded.
pub type Error = windows::core::Error;

/// Writes mono 16-bit 48 kHz PCM to an AAC-LC `.m4a` at 96 kbps.
pub struct Encoder;

impl Encoder {
    /// Creates `path`, replacing any existing file.
    pub fn create(_path: &Path) -> Result<Self, Error> {
        todo!()
    }

    /// Appends samples, which play one after another at [`SAMPLE_RATE`].
    pub fn write(&mut self, _samples: &[i16]) -> Result<(), Error> {
        todo!()
    }

    /// Completes the file. Until this returns, the file is not playable.
    pub fn finish(self) -> Result<(), Error> {
        todo!()
    }
}
