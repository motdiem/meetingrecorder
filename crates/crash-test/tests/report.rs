//! Writes the report of a run, and the moments that the writers are killed.

use std::time::Duration;

use crash_test::{
    Method,
    progress::{Flushed, Progress},
    report::{self, Outcome, Run, Settings, Trial},
    stops,
};

const MS: Duration = Duration::from_millis(1);

fn outcome(kept: u64, unmatched: u64) -> Outcome {
    Outcome {
        kept,
        unmatched,
        problem: None,
        windows: None,
    }
}

fn progress(written: u64, flushed: Option<(u64, u64)>, flushes: usize) -> Progress {
    Progress {
        written,
        flushed: flushed.map(|(samples, bytes)| Flushed {
            samples,
            bytes,
            took: 5 * MS,
        }),
        flushes,
        longest_flush: 12 * MS,
        finished: false,
        failure: None,
    }
}

#[test]
fn the_report_has_each_run_then_the_most_each_method_lost() {
    let settings = Settings {
        length: Duration::from_secs(20),
        flush: Duration::from_secs(1),
    };
    let trials = [
        Trial {
            method: Method::OwnFrames,
            runs: vec![
                Run {
                    killed_at: Some(4_100 * MS),
                    progress: progress(196_320, Some((192_000, 50_011)), 4),
                    file_bytes: 51_000,
                    recovered: Outcome {
                        windows: Some(Ok(197_376)),
                        ..outcome(194_400, 1_200)
                    },
                    power_cut: Some([outcome(190_080, 1_100), outcome(190_080, 1_100)]),
                },
                Run {
                    killed_at: None,
                    progress: Progress {
                        finished: true,
                        longest_flush: Duration::from_micros(31_440),
                        ..progress(960_000, Some((960_000, 240_000)), 20)
                    },
                    file_bytes: 240_500,
                    recovered: outcome(958_560, 1_400),
                    power_cut: None,
                },
            ],
        },
        Trial {
            method: Method::Mp4,
            runs: vec![
                Run {
                    killed_at: Some(8_350 * MS),
                    progress: progress(400_800, None, 0),
                    file_bytes: 0,
                    recovered: Outcome {
                        kept: 0,
                        unmatched: 0,
                        problem: Some("does not open: no format".into()),
                        windows: Some(Err("It is not a file. (0x1)".into())),
                    },
                    // More kept than written: the writer was killed between writing and saying
                    // so. Once by less than half a millisecond.
                    power_cut: Some([outcome(400_810, 0), outcome(401_280, 0)]),
                },
                Run {
                    killed_at: None,
                    progress: Progress {
                        failure: Some("Windows said no.".into()),
                        ..progress(480, None, 0)
                    },
                    file_bytes: 2_400_000,
                    recovered: outcome(0, 0),
                    power_cut: None,
                },
            ],
        },
    ];
    let expected = "\
Crash test

Each recording is 20.000 s long, and flushed to disk every 1.000 s.
Lost is what was written but not kept. Then comes what is decoded after what was kept, which
is not the recording. Windows decodes the file as players do, encoder delay included.

own-frames

  Killed at 0:04.100, with 4.090 s written and 4.000 s flushed
    Killed: kept 4.050 s, lost 0.040 s, then 0.025 s. Windows decodes 4.112 s.
    Power cut, end cut off: kept 3.960 s, lost 0.130 s, then 0.023 s
    Power cut, end zeroed: kept 3.960 s, lost 0.130 s, then 0.023 s
  Finished, with 20.000 s written
    Kept 19.970 s, lost 0.030 s, then 0.029 s
  The finished file has 12,025 bytes a second. It was flushed 20 times, at most in 31.4 ms.

mp4

  Killed at 0:08.350, with 8.350 s written and nothing flushed
    Killed: kept 0.000 s, lost 8.350 s, then 0.000 s. The file does not open: no format. Windows does not decode it: It is not a file. (0x1)
    Power cut, end cut off: kept 8.350 s, lost 0.000 s, then 0.000 s
    Power cut, end zeroed: kept 8.360 s, lost -0.010 s, then 0.000 s
  Finished, with 0.010 s written. Writing failed: Windows said no.
    Kept 0.000 s, lost 0.010 s, then 0.000 s
  The finished file has 120,000 bytes a second. It was never flushed.

The most lost, in seconds

Method             Killed   Power cut   Finished
own-frames          0.040       0.130      0.030
mp4                 8.350       0.000      0.010
";
    assert_eq!(report::write(&settings, &trials), expected);
}

#[test]
fn the_writers_are_killed_at_each_fifth_at_a_different_point_in_a_second() {
    assert_eq!(
        stops(Duration::from_secs(60)),
        [12_100, 24_350, 36_600, 48_850].map(Duration::from_millis)
    );
    assert_eq!(
        stops(Duration::from_secs(10)),
        [2_100, 4_350, 6_600, 8_850].map(Duration::from_millis)
    );
}
