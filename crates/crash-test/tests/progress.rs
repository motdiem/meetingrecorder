//! Reads what a writing copy said before it was killed or finished.

use std::time::Duration;

use crash_test::progress::{Event, Flushed, Progress};

#[test]
fn each_event_is_one_line() {
    let lines = [
        (Event::Wrote { samples: 480 }, "wrote 480\n"),
        (
            Event::Flushed(Flushed {
                samples: 48_000,
                bytes: 12_345,
                took: Duration::from_micros(15_250),
            }),
            "flushed 48000 12345 15250\n",
        ),
        (Event::Finished, "finished\n"),
        (
            Event::Failed("Access is denied.".into()),
            "failed Access is denied.\n",
        ),
    ];
    for (event, line) in lines {
        assert_eq!(event.to_string(), line);
    }
}

#[test]
fn the_last_of_each_is_kept_with_how_long_flushes_took() {
    let output = "wrote 480\nwrote 960\nflushed 960 300 900\nwrote 1440\nflushed 1440 400 2500\nwrote 1920\nflushed 1920 500 1200\nwrote 2400\n";
    assert_eq!(
        Progress::read(output),
        Progress {
            written: 2_400,
            flushed: Some(Flushed {
                samples: 1_920,
                bytes: 500,
                took: Duration::from_micros(1_200),
            }),
            flushes: 3,
            longest_flush: Duration::from_micros(2_500),
            finished: false,
            failure: None,
        }
    );
}

#[test]
fn a_line_cut_short_by_the_kill_is_left_out() {
    for output in [
        "wrote 480\nwrote 96",
        "wrote 480\nflushed 480 300",
        "wrote 480\nfinis",
    ] {
        let progress = Progress::read(output);
        assert_eq!(
            (progress.written, progress.flushed, progress.finished),
            (480, None, false),
            "{output:?}"
        );
    }
}

#[test]
fn an_end_and_a_failure_are_kept() {
    let progress = Progress::read("wrote 480\nfinished\n");
    assert!(progress.finished);
    let progress = Progress::read("wrote 480\nfinished 5\n");
    assert!(!progress.finished);
    let progress = Progress::read("wrote 480\nfailed It broke: twice.\n");
    assert_eq!(progress.failure.as_deref(), Some("It broke: twice."));
    assert!(!progress.finished);
}

#[test]
fn nothing_said_is_nothing_written() {
    assert_eq!(Progress::read(""), Progress::default());
}
