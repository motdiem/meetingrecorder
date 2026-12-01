use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::Duration,
};

use engine::capture::{Category, Role, StreamProperties, StreamSettings};

pub const USAGE: &str = "\
Records the microphone and the computer's sound, and reports how Windows behaved.

Usage: capture-test <length> [options]

  <length>           For example 30s, 5m or 2h. At most 3h.

Options:
  --follow           Move to the new device when a default device changes or is lost
  --out <folder>     Where to write. The folder must not exist.
                     Without this, it is capture-test-1 here, or the next free number.

Options that change how the streams are opened, to compare their effect on a call:
  --category <name>  Give the streams a category: other, communications, media or speech
  --raw              Ask for unprocessed sound. Without --category, the category is other.
  --by-id            Get each device by its identifier instead of by its role
  --communications-microphone
                     Record the microphone that Windows uses for calls
  --no-microphone    Record the outputs only
  --no-outputs       Record the microphone only
";

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub length: Duration,
    pub microphone: bool,
    pub outputs: bool,
    /// Which default microphone to record.
    pub microphone_role: Role,
    /// Move to the new device when a default device changes or is lost.
    pub follow: bool,
    pub settings: StreamSettings,
}

impl Options {
    pub fn new(length: Duration) -> Self {
        Self {
            length,
            microphone: true,
            outputs: true,
            microphone_role: Role::Default,
            follow: false,
            settings: StreamSettings::default(),
        }
    }

    /// Reads a command line, without the program's name. The folder is the one asked for, if
    /// any.
    pub fn parse(
        args: impl IntoIterator<Item = OsString>,
    ) -> Result<(Self, Option<PathBuf>), String> {
        let mut args = args.into_iter();
        let length = args.next().ok_or("The length is missing.")?;
        let length = length
            .to_str()
            .and_then(parse_length)
            .ok_or_else(|| format!("{} is not a length up to 3h.", length.display()))?;
        let mut options = Self::new(length);
        let mut folder = None;
        let mut category = None;
        let mut raw = false;
        while let Some(arg) = args.next() {
            match arg.to_str().unwrap_or_default() {
                "--follow" => options.follow = true,
                "--raw" => raw = true,
                "--by-id" => options.settings.by_id = true,
                "--communications-microphone" => options.microphone_role = Role::Communications,
                "--no-microphone" => options.microphone = false,
                "--no-outputs" => options.outputs = false,
                "--category" => {
                    category = Some(match args.next().as_deref().and_then(OsStr::to_str) {
                        Some("other") => Category::Other,
                        Some("communications") => Category::Communications,
                        Some("media") => Category::Media,
                        Some("speech") => Category::Speech,
                        _ => return Err("--category needs one of the names below.".into()),
                    });
                }
                "--out" => folder = Some(args.next().ok_or("--out needs a folder.")?.into()),
                _ => return Err(format!("{} is not an option.", arg.display())),
            }
        }
        if !options.microphone && !options.outputs {
            return Err("There is nothing to record.".into());
        }
        if category.is_some() || raw {
            options.settings.properties = Some(StreamProperties {
                category: category.unwrap_or(Category::Other),
                raw,
            });
        }
        Ok((options, folder))
    }
}

fn parse_length(text: &str) -> Option<Duration> {
    const LONGEST: Duration = Duration::from_secs(3 * 3600);

    let unit = text.chars().next_back()?;
    let number: u64 = text.strip_suffix(unit)?.parse().ok()?;
    let seconds = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    let length = Duration::from_secs(number.checked_mul(seconds)?);
    (!length.is_zero() && length <= LONGEST).then_some(length)
}
