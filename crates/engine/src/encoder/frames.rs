//! AAC frames with no container, from the AAC encoder that comes with Windows, used directly.

use std::mem::ManuallyDrop;

use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

use super::{Error, SAMPLE_RATE, Session, aac_type, buffer_of, pcm_type, time_at};

/// The header that comes before the AudioSpecificConfig in the encoder's `MF_MT_USER_DATA`:
/// the part of `HEAACWAVEINFO` after its `WAVEFORMATEX`.
const USER_DATA_HEADER: usize = 12;

/// Encodes mono 16-bit 48 kHz PCM to AAC-LC frames at 96 kbps, each a raw_data_block that
/// decodes to 1,024 samples.
///
/// Use an encoder only on the thread that created it.
pub struct FrameEncoder {
    transform: IMFTransform,
    /// Whether the encoder gives its own output samples, or needs some of `output_bytes`.
    gives_samples: bool,
    output_bytes: u32,
    config: Vec<u8>,
    samples_given: u64,
    // Last, so that it outlives the encoder: fields drop in declaration order.
    _session: Session,
}

impl FrameEncoder {
    pub fn create() -> Result<Self, Error> {
        let session = Session::start()?;
        // SAFETY: COM and Media Foundation are running on this thread, held by `session`, and
        // every argument is a live object or a plain value. The blob buffer has the length
        // passed with it.
        unsafe {
            let transform: IMFTransform =
                CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            transform.SetInputType(0, &pcm_type()?, 0)?;
            transform.SetOutputType(0, &aac_type()?, 0)?;
            let info = transform.GetOutputStreamInfo(0)?;
            let output = transform.GetOutputCurrentType(0)?;
            let mut user_data = vec![0; output.GetBlobSize(&MF_MT_USER_DATA)? as usize];
            output.GetBlob(&MF_MT_USER_DATA, &mut user_data, None)?;
            let config = user_data
                .get(USER_DATA_HEADER..)
                .unwrap_or_default()
                .to_vec();
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                transform,
                gives_samples: info.dwFlags
                    & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                        | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32
                    != 0,
                output_bytes: info.cbSize,
                config,
                samples_given: 0,
                _session: session,
            })
        }
    }

    /// The AudioSpecificConfig of ISO/IEC 14496-3 that describes the frames.
    pub fn config(&self) -> &[u8] {
        &self.config
    }

    /// Encodes samples, which play one after another at [`SAMPLE_RATE`], and returns the frames
    /// that are ready. The encoder holds back the last samples until it has a whole frame, and
    /// a frame or two more.
    ///
    /// After an error, part of `samples` may have been encoded: do not give them again.
    pub fn encode(&mut self, samples: &[i16]) -> Result<Vec<Vec<u8>>, Error> {
        let mut frames = Vec::new();
        // One second at a time, so that no buffer outgrows its 32-bit length.
        for second in samples.chunks(SAMPLE_RATE as usize) {
            let end = self.samples_given + second.len() as u64;
            let start_time = time_at(self.samples_given);
            // SAFETY: Media Foundation is running, and the objects belong to this thread,
            // which is the one that created them because `FrameEncoder` is not `Send`.
            unsafe {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer_of(second)?)?;
                sample.SetSampleTime(start_time)?;
                sample.SetSampleDuration(time_at(end) - start_time)?;
                loop {
                    match self.transform.ProcessInput(0, &sample, 0) {
                        Err(error) if error.code() == MF_E_NOTACCEPTING => {
                            self.take_frames(&mut frames)?;
                        }
                        result => break result?,
                    }
                }
            }
            self.samples_given = end;
            self.take_frames(&mut frames)?;
        }
        Ok(frames)
    }

    /// Encodes what the encoder holds, and returns the last frames.
    pub fn finish(mut self) -> Result<Vec<Vec<u8>>, Error> {
        // SAFETY: `transform` is live, and on the thread that created it.
        unsafe {
            self.transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.transform
                .ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        let mut frames = Vec::new();
        self.take_frames(&mut frames)?;
        Ok(frames)
    }

    fn take_frames(&mut self, frames: &mut Vec<Vec<u8>>) -> Result<(), Error> {
        loop {
            let sample = if self.gives_samples {
                None
            } else {
                // SAFETY: Media Foundation is running, and the arguments are plain values.
                unsafe {
                    let sample = MFCreateSample()?;
                    sample.AddBuffer(&MFCreateMemoryBuffer(self.output_bytes)?)?;
                    Some(sample)
                }
            };
            let mut output = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            // SAFETY: `output` and `status` are valid for the call. Afterwards each reference
            // that `output` holds, ours or one the encoder put there, is taken once, so that it
            // is released once.
            let (result, sample) = unsafe {
                let result = self.transform.ProcessOutput(0, &mut output, &mut status);
                drop(ManuallyDrop::take(&mut output[0].pEvents));
                (result, ManuallyDrop::take(&mut output[0].pSample))
            };
            match result {
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(error) => return Err(error),
                Ok(()) => {}
            }
            let Some(sample) = sample else { continue };
            frames.push(bytes_of(&sample)?);
        }
    }
}

fn bytes_of(sample: &IMFSample) -> Result<Vec<u8>, Error> {
    // SAFETY: between `Lock` and `Unlock`, `start` points to `length` readable bytes, and the
    // copy is the only access to them.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut start = std::ptr::null_mut();
        let mut length = 0;
        buffer.Lock(&mut start, None, Some(&mut length))?;
        let bytes = std::slice::from_raw_parts(start, length as usize).to_vec();
        buffer.Unlock()?;
        Ok(bytes)
    }
}
