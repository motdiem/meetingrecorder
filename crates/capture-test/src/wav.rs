use std::{
    fs::File,
    io::{self, BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

const HEADER_BYTES: u32 = 44;

/// Writes mono 16-bit sound. The header is right after each [`Wav::flush`], so a recording that
/// is cut short still plays.
pub struct Wav {
    file: BufWriter<File>,
    data_bytes: u32,
}

impl Wav {
    /// Fails if `path` exists.
    pub fn create(path: &Path, rate: u32) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create_new(path)?);
        file.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        file.write_all(&16_u32.to_le_bytes())?;
        file.write_all(&1_u16.to_le_bytes())?; // PCM
        file.write_all(&1_u16.to_le_bytes())?; // channels
        file.write_all(&rate.to_le_bytes())?;
        file.write_all(&(rate * 2).to_le_bytes())?; // bytes per second
        file.write_all(&2_u16.to_le_bytes())?; // bytes per frame
        file.write_all(&16_u16.to_le_bytes())?; // bits per sample
        file.write_all(b"data\0\0\0\0")?;
        let mut wav = Self {
            file,
            data_bytes: 0,
        };
        wav.flush()?;
        Ok(wav)
    }

    pub fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let data_bytes = u32::try_from(size_of_val(samples) / 2)
            .ok()
            .and_then(|added| self.data_bytes.checked_add(added))
            .filter(|bytes| bytes.checked_add(HEADER_BYTES).is_some())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        for sample in samples {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "float to integer casts saturate, which is the clipping wanted here"
            )]
            let sample = (sample * 32_768.0) as i16;
            self.file.write_all(&sample.to_le_bytes())?;
        }
        self.data_bytes = data_bytes;
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        let end = self.file.seek(SeekFrom::End(0))?;
        self.file.seek(SeekFrom::Start(4))?;
        self.file
            .write_all(&(self.data_bytes + HEADER_BYTES - 8).to_le_bytes())?;
        self.file
            .seek(SeekFrom::Start(u64::from(HEADER_BYTES) - 4))?;
        self.file.write_all(&self.data_bytes.to_le_bytes())?;
        self.file.seek(SeekFrom::Start(end))?;
        self.file.flush()
    }
}
