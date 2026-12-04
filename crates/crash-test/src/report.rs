//! The report: what each method lost in each run, then the most that each lost.

use std::{fmt::Write, time::Duration};

use crate::{
    Method, decode,
    measure::compare,
    progress::Progress,
    sound::{RATE, samples_in},
};

pub struct Settings {
    pub length: Duration,
    pub flush: Duration,
}

/// Every run of one method.
pub struct Trial {
    pub method: Method,
    pub runs: Vec<Run>,
}

pub struct Run {
    /// When the writer was killed, or `None` for the run that finished.
    pub killed_at: Option<Duration>,
    pub progress: Progress,
    pub file_bytes: u64,
    /// From the file as the writer left it.
    pub recovered: Outcome,
    /// From only what was flushed, with what came after it cut off, then zeroed, as a power cut
    /// can leave it. `None` for the run that finished.
    pub power_cut: Option<[Outcome; 2]>,
}

/// What a recovered file holds of the recording.
pub struct Outcome {
    /// Samples of the recording, from its start.
    pub kept: u64,
    /// Samples decoded after those, which are not the recording.
    pub unmatched: u64,
    /// Why the file did not decode to the end, if it did not.
    pub problem: Option<String>,
    /// The samples that Windows decodes from the file, or why it does not, if it was asked.
    pub windows: Option<Result<u64, String>>,
}

impl Outcome {
    /// Decodes a recovered `.m4a` and finds the recording in it, or keeps why there is none.
    /// Windows is not asked.
    pub fn of(recovered: Result<Vec<u8>, String>) -> Self {
        match recovered {
            Ok(m4a) => {
                let decoded = decode(m4a);
                let found = compare(&decoded.samples);
                Self {
                    kept: found.kept,
                    unmatched: found.unmatched,
                    problem: decoded.problem,
                    windows: None,
                }
            }
            Err(problem) => Self {
                kept: 0,
                unmatched: 0,
                problem: Some(problem),
                windows: None,
            },
        }
    }
}

pub fn write(settings: &Settings, trials: &[Trial]) -> String {
    let mut text = String::new();
    // Writing to a `String` cannot fail.
    let mut line = |line: std::fmt::Arguments| writeln!(text, "{line}").expect("a String");
    line(format_args!("Crash test\n"));
    line(format_args!(
        "Each recording is {} long, and flushed to disk every {}.",
        seconds(samples_in(settings.length).into()),
        seconds(samples_in(settings.flush).into()),
    ));
    line(format_args!(
        "Lost is what was written but not kept. Then comes what is decoded after what was kept, which\nis not the recording. Windows decodes the file as players do."
    ));
    for trial in trials {
        line(format_args!("\n{}\n", trial.method.name()));
        for run in &trial.runs {
            let written = run.progress.written;
            let failure = run
                .progress
                .failure
                .as_ref()
                .map(|failure| format!(". Writing failed: {failure}"))
                .unwrap_or_default();
            match run.killed_at {
                Some(at) => {
                    let flushed = match &run.progress.flushed {
                        Some(flushed) => format!("{} flushed", seconds(flushed.samples.into())),
                        None => "nothing flushed".into(),
                    };
                    line(format_args!(
                        "  Killed at {}, with {} written and {flushed}{failure}",
                        clock_time(at),
                        seconds(written.into()),
                    ));
                    line(format_args!(
                        "    Killed: {}",
                        outcome(&run.recovered, written)
                    ));
                    for (case, outcome_after) in ["end cut off", "end zeroed"]
                        .iter()
                        .zip(run.power_cut.iter().flatten())
                    {
                        line(format_args!(
                            "    Power cut, {case}: {}",
                            outcome(outcome_after, written)
                        ));
                    }
                }
                None => {
                    // A writer that failed, hung, or died without a word did not finish.
                    let ended = if run.progress.finished {
                        "Finished"
                    } else {
                        "Did not finish"
                    };
                    line(format_args!(
                        "  {ended}, with {} written{failure}",
                        seconds(written.into())
                    ));
                    let text = outcome(&run.recovered, written);
                    line(format_args!("    K{}", &text[1..]));
                    let bytes_a_second = run.file_bytes * 1_000
                        / u64::try_from(settings.length.as_millis())
                            .unwrap_or(u64::MAX)
                            .max(1);
                    let flushes = match run.progress.flushes {
                        0 => "It was never flushed.".into(),
                        times => format!(
                            "It was flushed {times} times, at most in {:.1} ms.",
                            run.progress.longest_flush.as_secs_f64() * 1_000.0
                        ),
                    };
                    line(format_args!(
                        "  The finished file has {} bytes a second. {flushes}",
                        thousands(bytes_a_second)
                    ));
                }
            }
        }
    }
    line(format_args!("\nThe most lost, in seconds\n"));
    line(format_args!(
        "{:<16}{:>9}{:>12}{:>11}",
        "Method", "Killed", "Power cut", "Finished"
    ));
    for trial in trials {
        let most = |outcomes: &mut dyn Iterator<Item = (&Run, &Outcome)>| {
            let lost = outcomes.map(|(run, outcome)| lost(outcome, run.progress.written));
            lost.max().map_or_else(|| "-".into(), number)
        };
        let killed = trial.runs.iter().filter(|run| run.killed_at.is_some());
        let finished = trial.runs.iter().filter(|run| run.killed_at.is_none());
        line(format_args!(
            "{:<16}{:>9}{:>12}{:>11}",
            trial.method.name(),
            most(&mut killed.clone().map(|run| (run, &run.recovered))),
            most(&mut killed.flat_map(|run| run.power_cut.iter().flatten().map(move |o| (run, o)))),
            most(&mut finished.map(|run| (run, &run.recovered))),
        ));
    }
    text
}

fn outcome(outcome: &Outcome, written: u64) -> String {
    let problem = outcome
        .problem
        .as_ref()
        .map(|problem| format!(". The file {problem}"))
        .unwrap_or_default();
    let windows = match &outcome.windows {
        Some(Ok(samples)) => format!(". Windows decodes {}.", seconds((*samples).into())),
        Some(Err(problem)) => format!(". Windows does not decode it: {problem}"),
        None => String::new(),
    };
    format!(
        "kept {}, lost {}, then {}{problem}{windows}",
        seconds(outcome.kept.into()),
        seconds(lost(outcome, written)),
        seconds(outcome.unmatched.into()),
    )
}

/// In samples. Below zero when the writer was killed between writing and saying so.
fn lost(outcome: &Outcome, written: u64) -> i128 {
    i128::from(written) - i128::from(outcome.kept)
}

/// Samples as seconds, to the nearest millisecond.
fn seconds(samples: i128) -> String {
    format!("{} s", number(samples))
}

/// Samples as a number of seconds, to the nearest millisecond.
fn number(samples: i128) -> String {
    let rate = i128::from(RATE);
    let millis = (samples.abs() * 1_000 + rate / 2) / rate;
    let sign = if samples.is_negative() && millis > 0 {
        "-"
    } else {
        ""
    };
    format!("{sign}{}.{:03}", millis / 1_000, millis % 1_000)
}

fn clock_time(time: Duration) -> String {
    let seconds = time.as_secs();
    format!(
        "{}:{:02}.{:03}",
        seconds / 60,
        seconds % 60,
        time.subsec_millis()
    )
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
