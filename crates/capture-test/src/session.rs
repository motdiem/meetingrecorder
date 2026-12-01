use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::capture::{
    BUFFER, Category, Change, ClockReading, DeviceId, Direction, Failure, Packet, Role,
};

use crate::{
    Audio, Options, Stream,
    devices::{Devices, default_name, state_name},
    drift::Drift,
    report::{Report, clock_time},
    tally::{LONG_PAUSE, Tally},
    wav::Wav,
};

const READ_EVERY: Duration = Duration::from_millis(20);
const CLOCK_EVERY: Duration = Duration::from_secs(10);
const CHECK_DEVICES_EVERY: Duration = Duration::from_secs(1);
const COUNT_APPS_EVERY: Duration = Duration::from_millis(100);
/// More breaks than this in one recording are counted, but have no line of their own.
const BREAK_LINES: u64 = 100;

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
    let mut last_read = session.audio.now();
    session.match_defaults()?;
    session.read_clocks()?;
    let mut next_check = session.audio.now() + CHECK_DEVICES_EVERY;
    loop {
        session.audio.wait(READ_EVERY);
        let now = session.audio.now();
        let pause = now - last_read;
        if pause >= LONG_PAUSE {
            let ms = pause.as_millis();
            let text =
                format_args!("this tool did not read for {ms} ms, so breaks here may be its own");
            session.report.event(now, text)?;
        }
        last_read = now;
        session.read()?;
        session.end_seconds()?;
        session.read_clocks()?;
        let changed = session.report_changes()?;
        if now >= options.length {
            break;
        }
        if options.follow && (changed || now >= next_check) {
            next_check = now + CHECK_DEVICES_EVERY;
            session.match_defaults()?;
        }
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
    /// Why it is not being recorded, as last reported.
    obstacle: Option<String>,
    /// The last recording, and when it last received data.
    last_data: Option<(usize, Duration)>,
}

struct Recording<S> {
    device: DeviceId,
    stream: S,
    /// `None` once it cannot be written.
    wav: Option<Wav>,
    number: usize,
    /// What the report calls the device.
    device_label: String,
    opened: Duration,
    tally: Tally,
    next_count: Duration,
    next_clock: Duration,
    clock_drift: Drift,
    packet_drift: Drift,
    last_packet: Option<ClockReading>,
}

impl<S: Stream> Recording<S> {
    fn flush(&mut self, report: &mut Report, source: &str, now: Duration) -> io::Result<()> {
        match self.wav.as_mut().map(Wav::flush) {
            Some(Err(error)) => self.give_up_writing(report, source, now, &error),
            _ => Ok(()),
        }
    }

    fn give_up_writing(
        &mut self,
        report: &mut Report,
        source: &str,
        now: Duration,
        error: &io::Error,
    ) -> io::Result<()> {
        self.wav = None;
        // Not the whole error, which could name the file.
        let (number, kind) = (self.number, error.kind());
        let text = format_args!(
            "{source}: cannot write recording {number}, so only the report goes on: {kind}"
        );
        report.event(now, text)
    }
}

/// What a source should be recorded from.
enum Wanted {
    Device(DeviceId),
    /// Nothing, and why.
    Nothing(&'static str),
    /// Windows did not say, so whatever it is recorded from now.
    Unknown(Option<DeviceId>, Failure),
}

impl Wanted {
    fn device(&self) -> Option<&DeviceId> {
        match self {
            Self::Device(device) => Some(device),
            Self::Nothing(_) => None,
            Self::Unknown(device, _) => device.as_ref(),
        }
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
        obstacle: None,
        last_data: None,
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
        let category = settings
            .properties
            .map_or("not set", |properties| category_name(properties.category));
        report.line(format_args!("category: {category}"))?;
        let processing = if settings.properties.is_some_and(|properties| properties.raw) {
            "raw"
        } else {
            "default"
        };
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

    /// Records each source from the device that is now its default.
    fn match_defaults(&mut self) -> io::Result<()> {
        let mut wanted: Vec<Wanted> = Vec::new();
        for source in &self.sources {
            let open = source.open.as_ref().map(|open| &open.device);
            let want = match self.audio.default_device(source.direction, source.role) {
                Ok(Some(device)) => Wanted::Device(device),
                Ok(None) => Wanted::Nothing("there is no such device"),
                Err(failure) => Wanted::Unknown(open.cloned(), failure),
            };
            let taken = want
                .device()
                .is_some_and(|device| wanted.iter().any(|other| other.device() == Some(device)));
            wanted.push(if taken {
                Wanted::Nothing("same device as the default output")
            } else {
                want
            });
        }
        // Close first, so that no device is open twice when two outputs swap.
        for (index, want) in wanted.iter().enumerate() {
            let source = &self.sources[index];
            if let Some(open) = &source.open
                && want.device() != Some(&open.device)
            {
                let text = format!("{}: leaving {}", source.name, open.device_label);
                self.report.event(self.audio.now(), text)?;
                self.close(index)?;
            }
        }
        for (index, want) in wanted.into_iter().enumerate() {
            match want {
                Wanted::Device(device) if self.sources[index].open.is_none() => {
                    self.open(index, device)?;
                }
                Wanted::Device(_) => self.sources[index].obstacle = None,
                Wanted::Nothing(why) => self.report_obstacle(index, why.into())?,
                Wanted::Unknown(_, failure) => {
                    let obstacle = format!("cannot tell which device it is: {failure}");
                    self.report_obstacle(index, obstacle)?;
                }
            }
        }
        Ok(())
    }

    /// Reports why a source is not being recorded, unless that is already known.
    fn report_obstacle(&mut self, index: usize, obstacle: String) -> io::Result<()> {
        let source = &mut self.sources[index];
        if source.obstacle.as_ref() != Some(&obstacle) {
            let text = format_args!("{}: {obstacle}", source.name);
            self.report.event(self.audio.now(), text)?;
            source.obstacle = Some(obstacle);
        }
        Ok(())
    }

    /// Reports what Windows announced. Returns whether there was anything.
    fn report_changes(&mut self) -> io::Result<bool> {
        let changes = self.audio.changes();
        for (at, change) in &changes {
            let device = match change {
                Change::Default { device, .. } => device.as_ref(),
                Change::State { device, .. } | Change::Added(device) | Change::Removed(device) => {
                    Some(device)
                }
            };
            if let Some(device) = device {
                self.learn(device)?;
            }
            let label = device.map(|device| self.devices.label(device));
            let label = label.unwrap_or_default();
            let text = match change {
                Change::Default {
                    direction,
                    role,
                    device,
                } => {
                    let default = default_name(*direction, *role);
                    match device {
                        Some(_) => format!("the {default} is now {label}"),
                        None => format!("there is no {default} now"),
                    }
                }
                Change::State { state, .. } => format!("{label} is now {}", state_name(*state)),
                Change::Added(_) => format!("{label} was added"),
                Change::Removed(_) => format!("{label} was removed"),
            };
            self.report.event(*at, format_args!("Windows: {text}"))?;
        }
        Ok(!changes.is_empty())
    }

    /// Lists a device that has appeared since the start.
    fn learn(&mut self, device: &DeviceId) -> io::Result<()> {
        if self.devices.knows(device) {
            return Ok(());
        }
        // If the devices cannot be listed, this one stays unknown.
        if let Ok(known_before) = self.devices.update(self.audio) {
            for line in self.devices.describe(known_before, self.audio) {
                self.report.event(self.audio.now(), line)?;
            }
        }
        Ok(())
    }

    fn open(&mut self, index: usize, device: DeviceId) -> io::Result<()> {
        self.learn(&device)?;
        let source = &mut self.sources[index];
        let name = source.name;
        let label = self.devices.label(&device);
        let settings = &self.options.settings;
        let opened = self
            .audio
            .open(source.direction, source.role, &device, settings);
        let now = self.audio.now();
        let mut stream = match opened {
            Ok(stream) => stream,
            Err(failure) => {
                let obstacle = format!("could not open {label}: {failure}");
                return self.report_obstacle(index, obstacle);
            }
        };
        source.obstacle = None;
        source.recordings += 1;
        let recording = source.recordings;
        let format = stream.format();
        let file = format!("{}-{recording}.wav", name.replace(' ', "-"));
        let wav = Wav::create(&self.folder.join(file), format.rate);
        let apps = (source.direction == Direction::Output).then(|| stream.apps_playing());
        let open = source.open.insert(Recording {
            device,
            stream,
            wav: None,
            number: recording,
            device_label: label,
            opened: now,
            tally: Tally::new(format.rate, now, apps.as_ref()),
            next_count: now + COUNT_APPS_EVERY,
            next_clock: now,
            clock_drift: Drift::default(),
            packet_drift: Drift::default(),
            last_packet: None,
        });
        self.report.event(
            now,
            format_args!(
                "{name}: opened {} as recording {recording}: {} Hz, {} channels, {}-bit {}, buffer {} ms",
                open.device_label,
                format.rate,
                format.channels,
                format.bits,
                if format.float { "float" } else { "integer" },
                u64::from(format.buffer_frames) * 1000 / u64::from(format.rate),
            ),
        )?;
        match wav {
            Ok(wav) => open.wav = Some(wav),
            Err(error) => open.give_up_writing(&mut self.report, name, now, &error)?,
        }
        Ok(())
    }

    fn read(&mut self) -> io::Result<()> {
        for index in 0..self.sources.len() {
            while let Some(open) = &mut self.sources[index].open {
                let packet = match open.stream.read() {
                    Ok(Some(packet)) => packet,
                    Ok(None) => break,
                    Err(failure) => {
                        let label = open.device_label.clone();
                        let name = self.sources[index].name;
                        let text = format!("{name}: lost {label}: {failure}");
                        self.report.event(self.audio.now(), text)?;
                        self.close(index)?;
                        break;
                    }
                };
                self.keep(index, &packet)?;
            }
        }
        Ok(())
    }

    fn keep(&mut self, index: usize, packet: &Packet) -> io::Result<()> {
        let now = self.audio.now();
        let source = &mut self.sources[index];
        let Some(open) = &mut source.open else {
            return Ok(());
        };
        if let Some(wav) = &mut open.wav
            && let Err(error) = wav.write(&packet.samples)
        {
            open.give_up_writing(&mut self.report, source.name, now, &error)?;
        }
        open.last_packet = packet.reading.or(open.last_packet);
        let data_is_back = open.tally.packet(packet);
        if packet.discontinuity && open.tally.breaks() <= BREAK_LINES {
            let text = format_args!("{}: Windows marks a break in the sound", source.name);
            self.report.event(now, text)?;
            if open.tally.breaks() == BREAK_LINES {
                let (name, number) = (source.name, open.number);
                let text =
                    format_args!("{name}: later breaks in recording {number} are only counted");
                self.report.event(now, text)?;
            }
        }
        match source.last_data {
            Some((recording, last)) if recording != open.number => {
                let gap = (now - last).as_secs_f64();
                let text = format_args!(
                    "{}: first data, {gap:.3} s after the last of recording {recording}",
                    source.name
                );
                self.report.event(now, text)?;
            }
            _ if data_is_back => {
                let text = format_args!("{}: data again", source.name);
                self.report.event(now, text)?;
            }
            _ => {}
        }
        source.last_data = Some((open.number, now));
        Ok(())
    }

    fn end_seconds(&mut self) -> io::Result<()> {
        let now = self.audio.now();
        for source in &mut self.sources {
            let Some(open) = &mut source.open else {
                continue;
            };
            let second_is_over = open.tally.second_is_over(now);
            let mut apps = None;
            if source.direction == Direction::Output && (second_is_over || now >= open.next_count) {
                open.next_count = now + COUNT_APPS_EVERY;
                let count = open.stream.apps_playing();
                if let Err(failure) = &count
                    && !source.apps_failure_reported
                {
                    source.apps_failure_reported = true;
                    let name = source.name;
                    let text = format_args!("{name}: cannot count the apps playing: {failure}");
                    self.report.event(now, text)?;
                }
                open.tally.apps(now, &count);
                apps = Some(count);
            }
            if second_is_over && open.tally.end_second(now) {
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
            // A stream can take a moment to start, so its first readings do not count.
            let counts = open.next_clock > open.opened;
            open.next_clock += CLOCK_EVERY;
            if open.next_clock <= now {
                // The tool was busy. Readings just after each other would say little.
                open.next_clock = now + CLOCK_EVERY;
            }
            open.flush(&mut self.report, source.name, now)?;
            let clock = match open.stream.clock() {
                Ok(reading) => {
                    if counts {
                        open.clock_drift.add(reading);
                    }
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
            if let Some(reading) = packet
                && counts
            {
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
        open.flush(&mut self.report, source.name, self.audio.now())?;
        self.summary.push(format!(
            "{}, recording {}, {}",
            source.name, open.number, open.device_label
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
