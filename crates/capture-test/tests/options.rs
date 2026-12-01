//! Reads command lines, and checks every option that comes out.

use std::{ffi::OsString, path::PathBuf, time::Duration};

use capture_test::Options;
use engine::capture::{Category, Role, StreamProperties, StreamSettings};

const MINUTE: Duration = Duration::from_secs(60);

fn parse(line: &str) -> Result<(Options, Option<PathBuf>), String> {
    Options::parse(line.split_whitespace().map(OsString::from))
}

fn usual() -> Options {
    Options {
        length: MINUTE,
        microphone: true,
        outputs: true,
        microphone_role: Role::Default,
        follow: false,
        settings: StreamSettings {
            properties: None,
            by_id: false,
        },
    }
}

#[test]
fn a_length_is_in_seconds_minutes_or_hours_up_to_3_hours() {
    for (text, seconds) in [
        ("1s", 1),
        ("90s", 90),
        ("5m", 300),
        ("2h", 7200),
        ("3h", 10_800),
        ("10800s", 10_800),
    ] {
        let options = Options {
            length: Duration::from_secs(seconds),
            ..usual()
        };
        assert_eq!(parse(text), Ok((options, None)), "{text}");
    }
    for text in [
        "0s",
        "10801s",
        "181m",
        "4h",
        "30",
        "s",
        "-1s",
        "1.5h",
        "30x",
        "20000000000000000h",
    ] {
        let problem = format!("{text} is not a length up to 3h.");
        assert_eq!(parse(text), Err(problem), "{text}");
    }
    assert_eq!(parse(""), Err("The length is missing.".into()));
}

#[test]
fn each_option_changes_only_what_it_names() {
    let by_id = StreamSettings {
        by_id: true,
        ..usual().settings
    };
    for (line, options) in [
        ("1m", usual()),
        (
            "1m --follow",
            Options {
                follow: true,
                ..usual()
            },
        ),
        (
            "1m --by-id",
            Options {
                settings: by_id,
                ..usual()
            },
        ),
        (
            "1m --communications-microphone",
            Options {
                microphone_role: Role::Communications,
                ..usual()
            },
        ),
        (
            "1m --no-microphone",
            Options {
                microphone: false,
                ..usual()
            },
        ),
        (
            "1m --no-outputs",
            Options {
                outputs: false,
                ..usual()
            },
        ),
    ] {
        assert_eq!(parse(line), Ok((options, None)), "{line}");
    }
    let folder = Some(PathBuf::from("here"));
    assert_eq!(parse("1m --out here"), Ok((usual(), folder)));
}

#[test]
fn a_category_or_raw_gives_the_streams_properties() {
    for (line, category, raw) in [
        ("1m --category other", Category::Other, false),
        (
            "1m --category communications",
            Category::Communications,
            false,
        ),
        ("1m --category media", Category::Media, false),
        ("1m --category speech", Category::Speech, false),
        ("1m --raw", Category::Other, true),
        ("1m --raw --category speech", Category::Speech, true),
    ] {
        let mut options = usual();
        options.settings.properties = Some(StreamProperties { category, raw });
        assert_eq!(parse(line), Ok((options, None)), "{line}");
    }
}

#[test]
fn a_command_line_that_cannot_be_followed_is_refused() {
    for (line, problem) in [
        ("1m --loud", "--loud is not an option."),
        ("1m 2m", "2m is not an option."),
        ("1m --out", "--out needs a folder."),
        ("1m --category", "--category needs one of the names below."),
        (
            "1m --category music",
            "--category needs one of the names below.",
        ),
        (
            "1m --no-microphone --no-outputs",
            "There is nothing to record.",
        ),
    ] {
        assert_eq!(parse(line), Err(problem.into()), "{line}");
    }
}
