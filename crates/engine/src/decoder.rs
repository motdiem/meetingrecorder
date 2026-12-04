//! Decodes a file as a player on this PC would.

use std::path::Path;

use windows::{Win32::Media::MediaFoundation::*, core::HSTRING};

use crate::encoder::{Error, Session};

/// How many samples, for each channel, Windows decodes from the sound in the file at `path`.
pub fn decoded_samples(path: &Path) -> Result<u64, Error> {
    // Declared first, so that it outlives the reader: locals drop in reverse order.
    let _session = Session::start()?;
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: COM and Media Foundation are running on this thread, held by `_session`, every
    // argument is a live object, a plain value or a local that outlives the call, and the
    // objects stay on this thread.
    unsafe {
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
        let pcm = MFCreateMediaType()?;
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        reader.SetCurrentMediaType(stream, None, &pcm)?;
        let decoded = reader.GetCurrentMediaType(stream)?;
        let bytes_per_sample = u64::from(decoded.GetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT)?).max(1);
        let mut bytes = 0;
        loop {
            let mut flags = 0;
            let mut sample = None;
            reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(sample) = sample {
                bytes += u64::from(sample.GetTotalLength()?);
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(bytes / bytes_per_sample);
            }
        }
    }
}
