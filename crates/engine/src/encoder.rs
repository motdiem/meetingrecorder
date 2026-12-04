mod frames;

use std::path::Path;

use windows::{
    Win32::{
        Media::MediaFoundation::*, Storage::FileSystem::FILE_ATTRIBUTE_NORMAL, System::Com::*,
        UI::Shell::SHCreateStreamOnFileEx,
    },
    core::HSTRING,
};

/// Samples per second expected by [`Encoder::write`].
pub const SAMPLE_RATE: u32 = 48_000;

/// 96 kbps. The encoder accepts only 12, 16, 20 and 24 thousand bytes per second.
const BYTES_PER_SECOND: u32 = 12_000;

/// Media Foundation counts time in 100 ns units.
const UNITS_PER_SECOND: u64 = 10_000_000;

/// Why a recording could not be encoded.
pub type Error = windows::core::Error;

pub use frames::FrameEncoder;

/// How an [`Encoder`] stores the AAC frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// An `.m4a`, which plays only once it is finished.
    Mp4,
    /// An `.m4a` in fragments, from Media Foundation's fragmented MP4 sink.
    FragmentedMp4,
    /// An ADTS stream, a header before each frame, from Media Foundation's ADTS sink.
    Adts,
}

/// Writes mono 16-bit 48 kHz PCM to AAC-LC at 96 kbps, in an `.m4a` unless asked otherwise.
///
/// Use an encoder only on the thread that created it.
pub struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    samples_written: u64,
    // Last, so that it outlives the writer: fields drop in declaration order.
    _session: Session,
}

impl Encoder {
    /// Creates `path`, replacing any existing file.
    pub fn create(path: &Path) -> Result<Self, Error> {
        Self::create_as(path, Container::Mp4)
    }

    /// Creates `path`, replacing any existing file. While it is written, the file can be opened
    /// for writing elsewhere, for example to flush it to disk.
    pub fn create_as(path: &Path, container: Container) -> Result<Self, Error> {
        let session = Session::start()?;
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: COM and Media Foundation are running on this thread, held by `session`, and
        // every argument is a live object or a string that outlives the call.
        unsafe {
            // Media Foundation's own file does not let another handle write, even when asked to.
            let file = SHCreateStreamOnFileEx(
                &path,
                (STGM_READWRITE | STGM_CREATE | STGM_SHARE_DENY_NONE).0,
                FILE_ATTRIBUTE_NORMAL.0,
                true,
                None,
            )?;
            let file = MFCreateMFByteStreamOnStream(&file)?;
            let writer = MFCreateSinkWriterFromURL(&path, &file, &attributes(container)?)?;
            let stream = writer.AddStream(&aac_type()?)?;
            writer.SetInputMediaType(stream, &pcm_type()?, None)?;
            writer.BeginWriting()?;
            Ok(Self {
                writer,
                stream,
                samples_written: 0,
                _session: session,
            })
        }
    }

    /// Appends samples, which play one after another at [`SAMPLE_RATE`].
    ///
    /// After an error, part of `samples` may have been written: do not write them again.
    pub fn write(&mut self, samples: &[i16]) -> Result<(), Error> {
        // One second at a time, so that no buffer outgrows its 32-bit length.
        for second in samples.chunks(SAMPLE_RATE as usize) {
            self.write_buffer(second)?;
        }
        Ok(())
    }

    fn write_buffer(&mut self, samples: &[i16]) -> Result<(), Error> {
        let end = self.samples_written + samples.len() as u64;
        let start_time = time_at(self.samples_written);
        // SAFETY: Media Foundation is running, and the objects belong to this thread, which
        // is the one that created them because `Encoder` is not `Send`.
        unsafe {
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer_of(samples)?)?;
            sample.SetSampleTime(start_time)?;
            sample.SetSampleDuration(time_at(end) - start_time)?;
            self.writer.WriteSample(self.stream, &sample)?;
        }
        self.samples_written = end;
        Ok(())
    }

    /// Completes the file. Until this returns, the file is not playable.
    pub fn finish(self) -> Result<(), Error> {
        // SAFETY: `writer` is live, and on the thread that created it.
        unsafe { self.writer.Finalize() }
    }
}

/// Keeps Media Foundation running on this thread.
pub(crate) struct Session;

impl Session {
    pub(crate) fn start() -> Result<Self, Error> {
        // SAFETY: each call takes plain values. Each successful start is paired with one
        // stop, here or in `Drop`, on this same thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: a `Session` exists only after both calls in `start` succeeded, and it is
        // dropped on the thread that started it, because its only owner, `Encoder`, is not
        // `Send`.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// Without this, the file name's extension would choose the container.
fn attributes(container: Container) -> Result<IMFAttributes, Error> {
    let kind = match container {
        Container::Mp4 => MFTranscodeContainerType_MPEG4,
        Container::FragmentedMp4 => MFTranscodeContainerType_FMPEG4,
        Container::Adts => MFTranscodeContainerType_ADTS,
    };
    // SAFETY: the out pointer is a valid local, read only after the call succeeded, and
    // `SetGUID` copies the constants it is given.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.expect("MFCreateAttributes succeeded");
        attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &kind)?;
        Ok(attributes)
    }
}

fn aac_type() -> Result<IMFMediaType, Error> {
    let aac = mono_16_bit(&MFAudioFormat_AAC)?;
    // SAFETY: `aac` is live and the arguments are plain values.
    unsafe { aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, BYTES_PER_SECOND)? };
    Ok(aac)
}

fn pcm_type() -> Result<IMFMediaType, Error> {
    mono_16_bit(&MFAudioFormat_PCM)
}

fn mono_16_bit(format: &windows::core::GUID) -> Result<IMFMediaType, Error> {
    // SAFETY: `media` is live and the arguments are plain values or live references.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(&MF_MT_SUBTYPE, format)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
        Ok(media)
    }
}

fn buffer_of(samples: &[i16]) -> Result<IMFMediaBuffer, Error> {
    // `write` passes at most one second, far below the limit of a `u32`.
    let bytes = u32::try_from(size_of_val(samples)).expect("at most one second of samples");
    // SAFETY: the buffer holds `bytes` bytes, which `samples` also does, and between `Lock`
    // and `Unlock` the copy is the only access to it. It is newly allocated, so it cannot
    // overlap `samples`.
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes)?;
        let mut start = std::ptr::null_mut();
        buffer.Lock(&mut start, None, None)?;
        std::ptr::copy_nonoverlapping(samples.as_ptr().cast(), start, bytes as usize);
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes)?;
        Ok(buffer)
    }
}

fn time_at(samples: u64) -> i64 {
    (samples * UNITS_PER_SECOND / u64::from(SAMPLE_RATE)) as i64
}
