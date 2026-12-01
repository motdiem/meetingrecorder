use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::capture::{BUFFER, Category, DeviceId, Direction, Role};

use crate::{
    Audio, Options, Stream,
    devices::{Devices, default_name},
    report::Report,
    wav::Wav,
};

const READ_EVERY: Duration = Duration::from_millis(20);

/// Records into `folder`, which must not exist yet.
pub fn run<A: Audio>(audio: &mut A, options: &Options, folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)?;
    let mut session = Session {
        sources: sources(options),
        report: Report::create(&folder.join("report.txt"))?,
        devices: Devices::default(),
        folder: folder.to_owned(),
        audio,
        options,
    };
    session.describe()?;
    session.open_missing()?;
    while session.audio.now() < options.length {
        session.audio.wait(READ_EVERY);
        session.read()?;
    }
    session.finish()
}

struct Session<'a, A: Audio> {
    audio: &'a mut A,
    options: &'a Options,
    folder: PathBuf,
    report: Report,
    devices: Devices,
    sources: Vec<Source<A::Stream>>,
}

struct Source<S> {
    name: &'static str,
    direction: Direction,
    role: Role,
    recordings: usize,
    open: Option<Recording<S>>,
}

struct Recording<S> {
    device: DeviceId,
    stream: S,
    wav: Wav,
}

fn sources<S>(options: &Options) -> Vec<Source<S>> {
    let source = |name, direction, role| Source {
        name,
        direction,
        role,
        recordings: 0,
        open: None,
    };
    let mut sources = Vec::new();
    if options.microphone {
        let role = options.microphone_role;
        sources.push(source("microphone", Direction::Input, role));
    }
    if options.outputs {
        // The default output comes first: the other is compared with it.
        for role in [Role::Default, Role::Communications] {
            let name = default_name(Direction::Output, role);
            sources.push(source(name, Direction::Output, role));
        }
    }
    sources
}

impl<A: Audio> Session<'_, A> {
    fn describe(&mut self) -> io::Result<()> {
        let report = &mut self.report;
        report.line(format_args!(
            "Meeting Recorder capture test {}, {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::ARCH
        ))?;

        report.line("\nStream settings")?;
        let settings = &self.options.settings;
        report.line("share mode: shared")?;
        report.line("outputs: captured by loopback")?;
        let ms = READ_EVERY.as_millis();
        report.line(format_args!("reading: by timer, every {ms} ms"))?;
        let ms = BUFFER.as_millis();
        report.line(format_args!("buffer asked for: {ms} ms"))?;
        let category = settings.category.map_or("not set", category_name);
        report.line(format_args!("category: {category}"))?;
        let processing = if settings.raw { "raw" } else { "default" };
        report.line(format_args!("processing: {processing}"))?;
        let found_by = if settings.by_id { "identifier" } else { "role" };
        report.line(format_args!("devices found by: {found_by}"))?;
        let microphone = default_name(Direction::Input, self.options.microphone_role);
        report.line(format_args!("microphone: {microphone}"))?;
        let recorded = match (self.options.microphone, self.options.outputs) {
            (true, true) => "microphone, outputs",
            (true, false) => "microphone",
            (false, true) => "outputs",
            (false, false) => "nothing",
        };
        report.line(format_args!("recorded: {recorded}"))?;
        let follow = if self.options.follow { "yes" } else { "no" };
        report.line(format_args!("follow default devices: {follow}"))?;

        report.line("\nDevices")?;
        if let Err(failure) = self.devices.update(self.audio) {
            report.line(format_args!("could not list the devices: {failure}"))?;
        }
        for line in self.devices.describe(0, self.audio) {
            report.line(line)?;
        }
        report.line("\nRecording")
    }

    /// Opens every source that has a device of its own.
    fn open_missing(&mut self) -> io::Result<()> {
        for index in 0..self.sources.len() {
            let source = &self.sources[index];
            let now = self.audio.now();
            let device = match self.audio.default_device(source.direction, source.role) {
                Ok(Some(device)) => device,
                Ok(None) => {
                    let text = format_args!("{}: there is no such device", source.name);
                    self.report.event(now, text)?;
                    continue;
                }
                Err(failure) => {
                    let text = format_args!("{}: could not find it: {failure}", source.name);
                    self.report.event(now, text)?;
                    continue;
                }
            };
            let taken = self.sources[..index].iter().any(|other| {
                other.direction == source.direction
                    && other.open.as_ref().is_some_and(|open| open.device == device)
            });
            if taken {
                let name = source.name;
                let text = format_args!("{name}: same device as the default output");
                self.report.event(now, text)?;
                continue;
            }
            self.open(index, device)?;
        }
        Ok(())
    }

    fn open(&mut self, index: usize, device: DeviceId) -> io::Result<()> {
        let source = &mut self.sources[index];
        let name = source.name;
        let number = self.devices.number(&device).unwrap_or_default();
        let settings = &self.options.settings;
        let opened = self
            .audio
            .open(source.direction, source.role, &device, settings);
        let now = self.audio.now();
        let stream = match opened {
            Ok(stream) => stream,
            Err(failure) => {
                let text = format_args!("{name}: could not open device {number}: {failure}");
                return self.report.event(now, text);
            }
        };
        source.recordings += 1;
        let recording = source.recordings;
        let format = stream.format();
        let file = format!("{}-{recording}.wav", name.replace(' ', "-"));
        source.open = Some(Recording {
            device,
            stream,
            wav: Wav::create(&self.folder.join(file), format.rate)?,
        });
        self.report.event(
            now,
            format_args!(
                "{name}: opened device {number} as recording {recording}: {} Hz, {} channels, {}-bit {}, buffer {} ms",
                format.rate,
                format.channels,
                format.bits,
                if format.float { "float" } else { "integer" },
                u64::from(format.buffer_frames) * 1000 / u64::from(format.rate),
            ),
        )
    }

    fn read(&mut self) -> io::Result<()> {
        for source in &mut self.sources {
            if let Some(open) = &mut source.open {
                while let Ok(Some(packet)) = open.stream.read() {
                    open.wav.write(&packet.samples)?;
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        for source in &mut self.sources {
            if let Some(open) = &mut source.open {
                open.wav.flush()?;
            }
        }
        Ok(())
    }
}

fn category_name(category: Category) -> &'static str {
    match category {
        Category::Other => "other",
        Category::Communications => "communications",
        Category::Media => "media",
        Category::Speech => "speech",
    }
}
