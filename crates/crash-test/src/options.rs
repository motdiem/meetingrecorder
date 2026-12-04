//! The command line, of the tool and of the copies of it that write.

use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::Duration,
};

use crate::Method;

pub const USAGE: &str = "\
Writes a generated recording with each candidate crash-safe method, kills the writer at several
moments, and reports what can be recovered.

Usage: crash-test <length> [options]

  <length>           How long each recording would last, for example 30s or 5m. From 10s to 1h.

Options:
  --flush <length>   How often to flush the files to disk. Every 1s without this.
  --out <folder>     Where to write. The folder must not exist.
                     Without this, it is crash-test-1 here, or the next free number.
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Test {
        length: Duration,
        flush: Duration,
        folder: Option<PathBuf>,
    },
    /// What the tool starts a copy of itself with, to write one recording.
    Write {
        method: Method,
        file: PathBuf,
        length: Duration,
        flush: Duration,
    },
}

impl Command {
    /// Reads a command line, without the program's name.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut args = args.into_iter();
        let first = args.next().ok_or("The length is missing.")?;
        if first == "write" {
            return parse_write(args.collect())
                .ok_or_else(|| "That is not how a writing copy is started.".into());
        }
        let length = first
            .to_str()
            .and_then(parse_length)
            .filter(|length| (10..=3_600).contains(&length.as_secs()))
            .ok_or_else(|| format!("{} is not a length from 10s to 1h.", first.display()))?;
        let mut flush = Duration::from_secs(1);
        let mut folder = None;
        while let Some(arg) = args.next() {
            match arg.to_str().unwrap_or_default() {
                "--flush" => {
                    let text = args.next().ok_or("--flush needs a length.")?;
                    flush = text
                        .to_str()
                        .and_then(parse_length)
                        .filter(|flush| *flush <= length)
                        .ok_or_else(|| {
                            format!(
                                "{} is not a length from 1s to {}.",
                                text.display(),
                                first.display()
                            )
                        })?;
                }
                "--out" => folder = Some(args.next().ok_or("--out needs a folder.")?.into()),
                _ => return Err(format!("{} is not an option.", arg.display())),
            }
        }
        Ok(Self::Test {
            length,
            flush,
            folder,
        })
    }

    /// The command line, without the program's name, that [`Command::parse`] reads back as
    /// this. Only for [`Command::Write`].
    pub fn write_args(&self) -> Vec<OsString> {
        let Self::Write {
            method,
            file,
            length,
            flush,
        } = self
        else {
            return Vec::new();
        };
        vec![
            "write".into(),
            method.name().into(),
            file.into(),
            length.as_millis().to_string().into(),
            flush.as_millis().to_string().into(),
        ]
    }
}

fn parse_write(args: Vec<OsString>) -> Option<Command> {
    let [method, file, length, flush] = <[OsString; 4]>::try_from(args).ok()?;
    let millis = |text: &OsStr| text.to_str()?.parse().ok().map(Duration::from_millis);
    Some(Command::Write {
        method: Method::ALL
            .into_iter()
            .find(|m| method.to_str() == Some(m.name()))?,
        file: file.into(),
        length: millis(&length)?,
        flush: millis(&flush)?,
    })
}

/// A whole number of seconds, minutes or hours, but not none.
fn parse_length(text: &str) -> Option<Duration> {
    let unit = text.chars().next_back()?;
    let number: u64 = text.strip_suffix(unit)?.parse().ok()?;
    let seconds = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3_600,
        _ => return None,
    };
    let length = Duration::from_secs(number.checked_mul(seconds)?);
    (!length.is_zero()).then_some(length)
}

/// When the writers are killed: at each fifth of `length` but the last, plus 0.1, 0.35, 0.6 and
/// 0.85 s, so that each kill comes at a different point between two flushes a second apart.
pub fn stops(length: Duration) -> [Duration; 4] {
    [(1, 100), (2, 350), (3, 600), (4, 850)]
        .map(|(fifths, millis)| length * fifths / 5 + Duration::from_millis(millis))
}
