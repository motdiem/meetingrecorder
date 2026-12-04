//! What a writing copy of the tool says on its output, one line at a time, so that what it said
//! before it was killed can be read.

use std::{fmt, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// So many samples of the recording have been given to the method, from the start.
    Wrote {
        samples: u64,
    },
    Flushed(Flushed),
    /// The method has finished the file.
    Finished,
    Failed(String),
}

/// A flush to disk that completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flushed {
    /// Samples given to the method before the flush started.
    pub samples: u64,
    /// The file's length before the flush started: all of it is on the disk.
    pub bytes: u64,
    pub took: Duration,
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Wrote { samples } => writeln!(f, "wrote {samples}"),
            Self::Flushed(flushed) => writeln!(
                f,
                "flushed {} {} {}",
                flushed.samples,
                flushed.bytes,
                flushed.took.as_micros()
            ),
            Self::Finished => writeln!(f, "finished"),
            Self::Failed(problem) => writeln!(f, "failed {problem}"),
        }
    }
}

/// What a copy said, as far as it got.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Samples given to the method.
    pub written: u64,
    /// The last flush.
    pub flushed: Option<Flushed>,
    pub flushes: usize,
    pub longest_flush: Duration,
    pub finished: bool,
    pub failure: Option<String>,
}

impl Progress {
    /// Reads whole lines, and leaves out a last line that the kill cut short.
    pub fn read(output: &str) -> Self {
        let mut progress = Self::default();
        let whole = output.rsplit_once('\n').map_or("", |(whole, _)| whole);
        for line in whole.lines() {
            match parse(line) {
                Some(Event::Wrote { samples }) => progress.written = samples,
                Some(Event::Flushed(flushed)) => {
                    progress.flushes += 1;
                    progress.longest_flush = progress.longest_flush.max(flushed.took);
                    progress.flushed = Some(flushed);
                }
                Some(Event::Finished) => progress.finished = true,
                Some(Event::Failed(problem)) => progress.failure = Some(problem),
                None => {}
            }
        }
        progress
    }
}

fn parse(line: &str) -> Option<Event> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let numbers: Option<Vec<u64>> = rest.split(' ').map(|n| n.parse().ok()).collect();
    Some(match (word, numbers.as_deref()) {
        ("wrote", Some(&[samples])) => Event::Wrote { samples },
        ("flushed", Some(&[samples, bytes, micros])) => Event::Flushed(Flushed {
            samples,
            bytes,
            took: Duration::from_micros(micros),
        }),
        ("finished", _) if rest.is_empty() => Event::Finished,
        ("failed", _) => Event::Failed(rest.into()),
        _ => return None,
    })
}
