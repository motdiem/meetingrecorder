use std::process::ExitCode;

#[cfg(windows)]
mod pc;

#[cfg(windows)]
fn main() -> ExitCode {
    use std::{env, path::PathBuf};

    use capture_test::{Options, USAGE, run};

    let (options, folder) = match Options::parse(env::args_os().skip(1)) {
        Ok(parsed) => parsed,
        Err(problem) => {
            eprintln!("{problem}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let folder = folder.unwrap_or_else(|| {
        (1..)
            .map(|n| PathBuf::from(format!("capture-test-{n}")))
            .find(|folder| !folder.exists())
            .expect("the numbers do not run out")
    });
    let mut pc = match pc::Pc::new() {
        Ok(pc) => pc,
        Err(failure) => {
            eprintln!("Windows gave no access to its audio devices: {failure}");
            return ExitCode::FAILURE;
        }
    };
    match run(&mut pc, &options, &folder) {
        Ok(()) => {
            println!("\nThe report is {}", folder.join("report.txt").display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not write to {}: {error}", folder.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("This program needs Windows.");
    ExitCode::FAILURE
}
