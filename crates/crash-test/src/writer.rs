//! A writing copy of the tool: writes the generated recording with one method, as it would be
//! recorded, flushing the file to disk regularly, and says how far it got.

use std::{
    fs::{File, OpenOptions},
    path::Path,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use crash_test::{
    Method, framed,
    progress::{Event, Flushed},
    sound::{self, RATE},
};
use engine::{Container, Encoder, FrameEncoder};

/// Samples given at a time: 10 ms, as Windows delivers captured sound.
const CHUNK: usize = 480;

pub fn write(method: Method, file: &Path, length: Duration, flush: Duration) -> ExitCode {
    match write_all(method, file, length, flush) {
        Ok(()) => {
            print!("{}", Event::Finished);
            ExitCode::SUCCESS
        }
        Err(problem) => {
            print!("{}", Event::Failed(problem));
            ExitCode::FAILURE
        }
    }
}

enum Sink {
    Frames {
        encoder: FrameEncoder,
        file: framed::Writer<File>,
    },
    MediaFoundation(Encoder),
}

impl Sink {
    fn write(&mut self, samples: &[i16]) -> Result<(), String> {
        match self {
            Self::Frames { encoder, file } => {
                for frame in encoder.encode(samples).map_err(|e| e.to_string())? {
                    file.frame(&frame).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            Self::MediaFoundation(encoder) => encoder.write(samples).map_err(|e| e.to_string()),
        }
    }

    fn finish(self) -> Result<(), String> {
        match self {
            Self::Frames { encoder, mut file } => {
                for frame in encoder.finish().map_err(|e| e.to_string())? {
                    file.frame(&frame).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            Self::MediaFoundation(encoder) => encoder.finish().map_err(|e| e.to_string()),
        }
    }
}

fn write_all(method: Method, path: &Path, length: Duration, flush: Duration) -> Result<(), String> {
    let media_foundation = |container| {
        Encoder::create_as(path, container)
            .map(Sink::MediaFoundation)
            .map_err(|e| format!("cannot start: {e}"))
    };
    let mut sink = match method {
        Method::OwnFrames => {
            let encoder = FrameEncoder::create().map_err(|e| format!("cannot start: {e}"))?;
            let file = File::create(path).map_err(|e| format!("cannot create the file: {e}"))?;
            let file = framed::Writer::new(file, encoder.config())
                .map_err(|e| format!("cannot write the file: {e}"))?;
            Sink::Frames { encoder, file }
        }
        Method::FragmentedMp4 => media_foundation(Container::FragmentedMp4)?,
        Method::Adts => media_foundation(Container::Adts)?,
        Method::Mp4 => media_foundation(Container::Mp4)?,
    };
    // Another handle on the same file, to flush it: Windows flushes all of a file's data,
    // whichever handle wrote it.
    let flusher = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| format!("cannot open the file to flush it: {e}"))?;

    let total = sound::samples_in(length);
    let flush_every = sound::samples_in(flush);
    let mut next_flush = flush_every;
    let mut written = 0;
    let start = Instant::now();
    while written < total {
        // As fast as the sound plays, as when it is recorded.
        let due = start + Duration::from_micros(written * 1_000_000 / u64::from(RATE));
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let count = CHUNK.min(usize::try_from(total - written).unwrap_or(CHUNK));
        sink.write(&sound::samples(written, count))?;
        written += count as u64;
        print!("{}", Event::Wrote { samples: written });
        if written >= next_flush {
            let bytes = flusher
                .metadata()
                .map_err(|e| format!("cannot read the file's length: {e}"))?
                .len();
            let began = Instant::now();
            flusher
                .sync_data()
                .map_err(|e| format!("cannot flush the file: {e}"))?;
            let event = Event::Flushed(Flushed {
                samples: written,
                bytes,
                took: began.elapsed(),
            });
            print!("{event}");
            next_flush += flush_every;
        }
    }
    sink.finish().map_err(|e| format!("cannot finish: {e}"))
}
