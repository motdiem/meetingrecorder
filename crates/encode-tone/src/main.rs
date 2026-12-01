//! Encodes ten seconds of a 440 Hz tone, to show that the encoder works on this PC.

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("Usage: encode-tone <file.m4a>");
        return ExitCode::FAILURE;
    };
    match encode_tone(path.as_ref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Could not encode the tone: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
fn encode_tone(path: &std::path::Path) -> Result<(), engine::Error> {
    use std::f64::consts::TAU;

    const HERTZ: f64 = 440.0;
    const SECONDS: u32 = 10;

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a sine within the i16 range"
    )]
    let samples: Vec<i16> = (0..SECONDS * engine::SAMPLE_RATE)
        .map(|n| {
            let seconds = f64::from(n) / f64::from(engine::SAMPLE_RATE);
            ((TAU * HERTZ * seconds).sin() * 16_384.0) as i16
        })
        .collect();
    let mut encoder = engine::Encoder::create(path)?;
    for chunk in samples.chunks(engine::SAMPLE_RATE as usize) {
        encoder.write(chunk)?;
    }
    encoder.finish()
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("This program needs Windows.");
    ExitCode::FAILURE
}
