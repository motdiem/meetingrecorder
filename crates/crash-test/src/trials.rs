//! Starts a writing copy of this tool for each method and each moment, kills each at its moment,
//! and measures what can be recovered from what it left.

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command as Process, Stdio},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crash_test::{
    Command, Method, decode,
    measure::compare,
    progress::Progress,
    report::{self, Outcome, Run, Settings, Trial},
    stops,
};

/// How long after its length a writer may take to finish, before it is given up on.
const GRACE: Duration = Duration::from_secs(60);

struct Writer {
    method: Method,
    stop: Option<Duration>,
    file: PathBuf,
    child: Child,
    output: JoinHandle<String>,
}

pub fn run(length: Duration, flush: Duration, folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)?;
    let exe = env::current_exe()?;
    let moments = stops(length).map(Some).into_iter().chain([None]);
    let mut writers = Vec::new();
    println!("Writing for {} s with each method...", length.as_secs());
    for method in Method::ALL {
        for (number, stop) in moments.clone().enumerate() {
            let file = folder.join(format!(
                "{}-{}.{}",
                method.name(),
                number + 1,
                method.extension()
            ));
            let order = Command::Write {
                method,
                file: file.clone(),
                length,
                flush,
            };
            let mut child = Process::new(&exe)
                .args(order.write_args())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut stdout = child.stdout.take().expect("piped");
            let output = thread::spawn(move || {
                let mut output = String::new();
                // What was read before a failure is still worth having.
                let _ = stdout.read_to_string(&mut output);
                output
            });
            writers.push(Writer {
                method,
                stop,
                file,
                child,
                output,
            });
        }
    }

    // Every writer started at about the same time: kill each at its moment.
    let start = Instant::now();
    let mut kills: Vec<usize> = (0..writers.len())
        .filter(|&n| writers[n].stop.is_some())
        .collect();
    kills.sort_by_key(|&n| writers[n].stop);
    for n in kills {
        let at = writers[n].stop.expect("filtered");
        thread::sleep((start + at).saturating_duration_since(Instant::now()));
        // It may have ended already, which its output shows.
        let _ = writers[n].child.kill();
    }
    let deadline = start + length + GRACE;
    for writer in &mut writers {
        while writer.child.try_wait()?.is_none() {
            if Instant::now() > deadline {
                let _ = writer.child.kill();
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    println!("Recovering and decoding...");
    let mut trials: Vec<Trial> = Method::ALL
        .map(|method| Trial {
            method,
            runs: Vec::new(),
        })
        .into();
    for (number, writer) in writers.into_iter().enumerate() {
        let output = writer.output.join().unwrap_or_default();
        let name = format!("{}-{}-recovered.m4a", writer.method.name(), number % 5 + 1);
        let run = assess(
            writer.method,
            writer.stop,
            &writer.file,
            Progress::read(&output),
            &folder.join(name),
        )?;
        let trial = trials
            .iter_mut()
            .find(|trial| trial.method == writer.method)
            .expect("one for each method");
        trial.runs.push(run);
    }
    let text = report::write(&Settings { length, flush }, &trials);
    print!("\n{text}");
    fs::write(folder.join("report.txt"), text)
}

/// Recovers what a writer left, and saves the `.m4a` from it as `recovered`.
fn assess(
    method: Method,
    stop: Option<Duration>,
    file: &Path,
    progress: Progress,
    recovered_path: &Path,
) -> io::Result<Run> {
    // A writer that failed may have left no file.
    let bytes = fs::read(file).unwrap_or_default();
    let recovered = method.recover(&bytes);
    // The MP4 sink's file is taken as it is: a copy would add nothing.
    let windows = match (&recovered, method) {
        (Ok(_), Method::Mp4) => windows_decodes(file),
        (Ok(m4a), _) => {
            fs::write(recovered_path, m4a)?;
            windows_decodes(recovered_path)
        }
        (Err(_), _) => None,
    };
    let power_cut = stop.map(|_| {
        // Only what was flushed is sure to be on the disk.
        let flushed = progress.flushed.map_or(0, |flushed| flushed.bytes);
        let flushed = usize::try_from(flushed)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let mut zeroed = bytes.clone();
        zeroed[flushed..].fill(0);
        [
            outcome(method.recover(&bytes[..flushed])),
            outcome(method.recover(&zeroed)),
        ]
    });
    Ok(Run {
        killed_at: stop,
        progress,
        file_bytes: bytes.len() as u64,
        recovered: Outcome {
            windows,
            ..outcome(recovered)
        },
        power_cut,
    })
}

/// What Windows decodes from the file, as a player would.
#[cfg(windows)]
fn windows_decodes(path: &Path) -> Option<Result<u64, String>> {
    Some(engine::decoded_samples(path).map_err(|error| error.to_string()))
}

#[cfg(not(windows))]
fn windows_decodes(_: &Path) -> Option<Result<u64, String>> {
    None
}

fn outcome(recovered: Result<Vec<u8>, String>) -> Outcome {
    match recovered {
        Ok(m4a) => {
            let decoded = decode(m4a);
            let found = compare(&decoded.samples);
            Outcome {
                kept: found.kept,
                unmatched: found.unmatched,
                problem: decoded.problem,
                windows: None,
            }
        }
        Err(problem) => Outcome {
            kept: 0,
            unmatched: 0,
            problem: Some(problem),
            windows: None,
        },
    }
}
