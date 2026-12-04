//! Reads command lines, and checks every option that comes out.

use std::{ffi::OsString, path::PathBuf, time::Duration};

use crash_test::{Command, Method};

const SECOND: Duration = Duration::from_secs(1);

fn parse(line: &str) -> Result<Command, String> {
    Command::parse(line.split_whitespace().map(OsString::from))
}

fn test(length: u64, flush: u64, folder: Option<&str>) -> Command {
    Command::Test {
        length: Duration::from_secs(length),
        flush: Duration::from_secs(flush),
        folder: folder.map(PathBuf::from),
    }
}

#[test]
fn a_length_is_in_seconds_minutes_or_hours_from_10_seconds_to_1_hour() {
    for (text, seconds) in [
        ("10s", 10),
        ("90s", 90),
        ("5m", 300),
        ("1h", 3_600),
        ("60m", 3_600),
    ] {
        assert_eq!(parse(text), Ok(test(seconds, 1, None)), "{text}");
    }
    for text in [
        "9s",
        "0s",
        "3601s",
        "61m",
        "2h",
        "30",
        "s",
        "-1m",
        "1.5m",
        "30x",
        "20000000000000000h",
    ] {
        let problem = format!("{text} is not a length from 10s to 1h.");
        assert_eq!(parse(text), Err(problem), "{text}");
    }
    assert_eq!(parse(""), Err("The length is missing.".into()));
}

#[test]
fn flushes_are_every_second_unless_asked_otherwise() {
    assert_eq!(parse("2m --flush 5s"), Ok(test(120, 5, None)));
    assert_eq!(parse("2m --flush 2m"), Ok(test(120, 120, None)));
    assert_eq!(
        parse("2m --flush 1m --out here"),
        Ok(test(120, 60, Some("here")))
    );
    for line in ["2m --flush 0s", "2m --flush 121s", "2m --flush 5"] {
        assert!(
            parse(line)
                .unwrap_err()
                .contains("is not a length from 1s to"),
            "{line}"
        );
    }
    assert_eq!(parse("1m --flush"), Err("--flush needs a length.".into()));
}

#[test]
fn other_words_are_refused() {
    assert_eq!(parse("1m --out"), Err("--out needs a folder.".into()));
    assert_eq!(parse("1m --raw"), Err("--raw is not an option.".into()));
    assert_eq!(parse("1m 2m"), Err("2m is not an option.".into()));
}

#[test]
fn a_writing_copy_is_told_everything_in_milliseconds() {
    for method in Method::ALL {
        let line = format!("write {} out/file 60000 1000", method.name());
        let expected = Command::Write {
            method,
            file: "out/file".into(),
            length: 60 * SECOND,
            flush: SECOND,
        };
        assert_eq!(expected_args(&expected), line);
        assert_eq!(parse(&line), Ok(expected));
    }
    for line in [
        "write",
        "write mp3 f 1 1",
        "write mp4 f 1",
        "write mp4 f x 1",
        "write mp4 f 1 1 1",
    ] {
        assert_eq!(
            parse(line),
            Err("That is not how a writing copy is started.".into()),
            "{line}"
        );
    }
}

fn expected_args(command: &Command) -> String {
    let args: Vec<String> = command
        .write_args()
        .into_iter()
        .map(|arg| arg.into_string().unwrap())
        .collect();
    args.join(" ")
}

#[test]
fn the_methods_have_names_and_extensions() {
    let names: Vec<_> = Method::ALL.iter().map(|m| m.name()).collect();
    assert_eq!(names, ["own-frames", "fragmented-mp4", "adts", "mp4"]);
    let extensions: Vec<_> = Method::ALL.iter().map(|m| m.extension()).collect();
    assert_eq!(extensions, ["frames", "m4a", "aac", "m4a"]);
}
