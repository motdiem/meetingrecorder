use std::{env, path::PathBuf, process::ExitCode};

use crash_test::{Command, USAGE};

mod trials;
#[cfg(windows)]
mod writer;

fn main() -> ExitCode {
    let command = match Command::parse(env::args_os().skip(1)) {
        Ok(command) => command,
        Err(problem) => {
            eprintln!("{problem}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match command {
        Command::Write {
            method,
            file,
            length,
            flush,
        } => write(method, &file, length, flush),
        Command::Test {
            length,
            flush,
            folder,
        } => {
            let folder = folder.unwrap_or_else(|| {
                (1..)
                    .map(|n| PathBuf::from(format!("crash-test-{n}")))
                    .find(|folder| !folder.exists())
                    .expect("the numbers do not run out")
            });
            match trials::run(length, flush, &folder) {
                Ok(()) => {
                    println!("\nThe report is {}", folder.join("report.txt").display());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("Could not run the test in {}: {error}", folder.display());
                    ExitCode::FAILURE
                }
            }
        }
    }
}

#[cfg(windows)]
fn write(
    method: crash_test::Method,
    file: &std::path::Path,
    length: std::time::Duration,
    flush: std::time::Duration,
) -> ExitCode {
    writer::write(method, file, length, flush)
}

#[cfg(not(windows))]
fn write(
    _: crash_test::Method,
    _: &std::path::Path,
    _: std::time::Duration,
    _: std::time::Duration,
) -> ExitCode {
    print!(
        "{}",
        crash_test::progress::Event::Failed("This program needs Windows.".into())
    );
    ExitCode::FAILURE
}
