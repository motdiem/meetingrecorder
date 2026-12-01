use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::capture::{BUFFER, Category, ClockReading, DeviceId, Direction, Failure, Role};

use crate::{
    Audio, Options, Stream,
    devices::{Devices, default_name},
    drift::Drift,
    report::{Report, clock_time},
    tally::Tally,
    wav::Wav,
};

const READ_EVERY: Duration = Duration::from_millis(20);
const CLOCK_EVERY: Duration = Duration::from_secs(10);

/// Records into `folder`, which must not exist yet.
pub fn run<A: Audio>(audio: &mut A, options: &Options, folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)?;
    let mut session = Session {
        sources: sources(options),
        report: Report::create(&folder.join("report.txt"))?,
        devices: Devices::default(),
        folder: folder.to_owned(),
        summary: Vec::new(),
        audio,
        options,
    };
    session.describe()?;
    session.open_missing()?;
    session.read_clocks()?;
    while session.audio.now() < options.length {
        session.audio.wait(READ_EVERY);
        session.read()?;
        session.end_seconds()?;
        session.read_clocks()?;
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
    /// About the recordings that are closed.
    summary: Vec<String>,
}

struct Source<S> {
    name: &'static str,
    direction: Direction,
    role: Role,
    recordings: usize,
    open: Option<Recording<S>>,
    apps_failure_reported: bool,
    clock_failure_reported: bool,
}

struct Recording<S> {
    device: DeviceId,
    stream: S,
    wav: Wav,
    number: usize,
    device_number: usize,
    opened: Duration,
    tally: Tally,
    next_clock: Duration,
    clock_drift: Drift,
    packet_drift: Drift,
    last_packet: Option<ClockReading>,
}

impl<S: Stream> Recording<S> {
    /// `None` for an input: whether apps play matters only for an output.
    fn apps(&mut self, direction: Direction) -> Option<Result<usize, Failure>> {
        (direction == Direction::Output).then(|| self.stream.apps_playing())
    }
}

fn sources<S>(options: &Options) -> Vec<Source<S>> {
    let source = |name, direction, role| Source {
        name,
        direction,
        role,
        recordings: 0,
        open: None,
        apps_failure_reported: false,
        clock_failure_reported: false,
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
        let mut stream = match opened {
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
        let apps = (source.direction == Direction::Output).then(|| stream.apps_playing());
        source.open = Some(Recording {
            device,
            stream,
            wav: Wav::create(&self.folder.join(file), format.rate)?,
            number: recording,
            device_number: number,
            opened: now,
            tally: Tally::new(format.rate, now, apps.as_ref()),
            next_clock: now,
            clock_drift: Drift::default(),
            packet_drift: Drift::default(),
            last_packet: None,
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
                    open.last_packet = packet.reading.or(open.last_packet);
                    if open.tally.packet(&packet) {
                        let text = format_args!("{}: data again", source.name);
                        self.report.event(self.audio.now(), text)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn end_seconds(&mut self) -> io::Result<()> {
        let now = self.audio.now();
        for source in &mut self.sources {
            let Some(open) = &mut source.open else {
                continue;
            };
            if !open.tally.second_is_over(now) {
                continue;
            }
            let apps = open.apps(source.direction);
            if let Some(Err(failure)) = &apps
                && !source.apps_failure_reported
            {
                source.apps_failure_reported = true;
                let name = source.name;
                let text = format_args!("{name}: cannot count the apps playing: {failure}");
                self.report.event(now, text)?;
            }
            if open.tally.end_second(now, apps.as_ref()) {
                let apps = match apps {
                    Some(Ok(apps)) => format!("; other apps playing: {apps}"),
                    _ => String::new(),
                };
                let text = format_args!("{}: no data for 1 s{apps}", source.name);
                self.report.event(now, text)?;
            }
        }
        Ok(())
    }

    fn read_clocks(&mut self) -> io::Result<()> {
        let now = self.audio.now();
        for source in &mut self.sources {
            let Some(open) = &mut source.open else {
                continue;
            };
            if now < open.next_clock {
                continue;
            }
            open.next_clock += CLOCK_EVERY;
            open.wav.flush()?;
            let clock = match open.stream.clock() {
                Ok(reading) => {
                    open.clock_drift.add(reading);
                    reading_text(Some(&reading))
                }
                Err(failure) => {
                    if !source.clock_failure_reported {
                        source.clock_failure_reported = true;
                        let name = source.name;
                        let text = format_args!("{name}: cannot read the clock: {failure}");
                        self.report.event(now, text)?;
                    }
                    reading_text(None)
                }
            };
            let packet = open.last_packet;
            if let Some(reading) = packet {
                open.packet_drift.add(reading);
            }
            self.report.event(
                now,
                format_args!(
                    "{}, recording {}: clock {clock}; frames received={}; last packet {}",
                    source.name,
                    open.number,
                    open.tally.frames(),
                    reading_text(packet.as_ref()),
                ),
            )?;
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<()> {
        for index in 0..self.sources.len() {
            self.close(index)?;
        }
        self.report.line("\nSummary")?;
        for line in self.summary {
            self.report.line(line)?;
        }
        Ok(())
    }

    fn close(&mut self, index: usize) -> io::Result<()> {
        let source = &mut self.sources[index];
        let Some(mut open) = source.open.take() else {
            return Ok(());
        };
        open.wav.flush()?;
        self.summary.push(format!(
            "{}, recording {}, device {}",
            source.name, open.number, open.device_number
        ));
        let lasted = clock_time(self.audio.now() - open.opened);
        self.summary.extend(open.tally.describe(&lasted));
        self.summary.push(format!(
            "  clock against the PC's: {}",
            open.clock_drift.describe()
        ));
        self.summary.push(format!(
            "  packet times against the PC's: {}",
            open.packet_drift.describe()
        ));
        Ok(())
    }
}

fn reading_text(reading: Option<&ClockReading>) -> String {
    match reading {
        Some(r) => format!(
            "position={} frequency={} pc-time={}",
            r.position, r.frequency, r.pc_time
        ),
        None => "unknown".into(),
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
