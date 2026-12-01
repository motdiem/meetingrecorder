use std::{
    fmt::Display,
    fs::File,
    io::{self, Write},
    path::Path,
    time::Duration,
};

/// The report, written as it happens so that it survives the tool being killed. It also goes to
/// the console.
pub struct Report {
    file: File,
}

impl Report {
    /// Fails if `path` exists.
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = File::create_new(path)?;
        Ok(Self { file })
    }

    pub fn line(&mut self, text: impl Display) -> io::Result<()> {
        let line = format!("{text}\n");
        // The report matters more than a console that has gone away.
        let _ = io::stdout().write_all(line.as_bytes());
        self.file.write_all(line.as_bytes())
    }

    /// A line with the time since the recording began.
    pub fn event(&mut self, at: Duration, text: impl Display) -> io::Result<()> {
        let at = clock_time(at);
        self.line(format_args!("+{at} {text}"))
    }
}

pub fn clock_time(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let millis = time.subsec_millis();
    format!("{hours}:{minutes:02}:{:02}.{millis:03}", seconds % 60)
}
