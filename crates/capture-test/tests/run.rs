//! Runs the tool with simulated devices and time, and checks the report and the recordings.

use std::{
    cell::RefCell,
    collections::HashMap,
    env, fs,
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use capture_test::{Audio, Options, Stream, run};
use engine::capture::{
    Category, Change, ClockReading, Device, DeviceId, DeviceState, Direction, Failure, Format,
    Packet, Role, StreamProperties, StreamSettings,
};

const RATE: u32 = 48_000;

/// What a device gives its stream.
#[derive(Clone, Copy, PartialEq)]
enum Sound {
    /// Every sample has this value.
    Steady(f32),
    /// A running app, or a microphone, that gives zeros.
    Zeros,
    /// No packets at all, and a clock that stands still.
    Nothing,
}

struct SimDevice {
    device: Device,
    sound: Sound,
    apps: usize,
    hides_apps: bool,
    hides_clock: bool,
    /// Its packets are marked silent, after a gap, without a valid time.
    flags: [bool; 3],
    /// How much faster than the PC's clock this device runs, in parts per million.
    ppm: f64,
    /// How far its clock readings are off, in frames: every other one by this much.
    jitter: u64,
    /// How many frames its clock loses when it starts.
    late: u64,
    /// How many frames its clock has jumped forward.
    ahead: u64,
    /// How many of the next clock readings fail.
    failing_readings: usize,
    /// Why opening it fails, if it does.
    refuses: Option<Failure>,
    /// How long opening it takes.
    open_takes: Duration,
    /// Increases when streams open on it die.
    generation: usize,
}

#[derive(Default)]
struct World {
    now: Duration,
    devices: Vec<SimDevice>,
    defaults: HashMap<(Direction, Role), DeviceId>,
    /// What Windows announces, and when.
    changes: Vec<(Duration, Change)>,
    /// The default devices that Windows cannot name.
    hides_defaults: Vec<(Direction, Role)>,
    opened: Vec<(DeviceId, Role, StreamSettings)>,
    /// How often the apps playing were counted.
    app_counts: usize,
}

impl World {
    fn device(&mut self, id: &str) -> &mut SimDevice {
        self.devices
            .iter_mut()
            .find(|d| d.device.id.0 == id)
            .unwrap()
    }

    fn add(&mut self, id: &str, name: &str, direction: Direction, sound: Sound) {
        self.devices.push(SimDevice {
            device: Device {
                id: DeviceId(id.into()),
                name: name.into(),
                direction,
                state: DeviceState::Active,
            },
            sound,
            apps: 1,
            hides_apps: false,
            hides_clock: false,
            flags: [false; 3],
            ppm: 0.0,
            jitter: 0,
            late: 0,
            ahead: 0,
            failing_readings: 0,
            refuses: None,
            open_takes: Duration::ZERO,
            generation: 0,
        });
    }

    fn set_default(&mut self, direction: Direction, role: Role, id: &str) {
        let id = DeviceId(id.into());
        self.defaults.insert((direction, role), id.clone());
        self.announce(Change::Default {
            direction,
            role,
            device: Some(id),
        });
    }

    fn announce(&mut self, change: Change) {
        self.changes.push((self.now, change));
    }

    fn unplug(&mut self, id: &str) {
        self.device(id).generation += 1;
        self.device(id).refuses = Some(gone());
        self.announce(Change::State {
            device: DeviceId(id.into()),
            state: DeviceState::Unplugged,
        });
    }

    fn plug_in(&mut self, id: &str) {
        self.device(id).refuses = None;
        self.announce(Change::State {
            device: DeviceId(id.into()),
            state: DeviceState::Active,
        });
    }
}

fn gone() -> Failure {
    Failure {
        code: 0x8889_0004_u32.cast_signed(),
        message: "the device is gone".into(),
    }
}

type Event = (Duration, Box<dyn FnOnce(&mut World)>);

struct Sim {
    world: Rc<RefCell<World>>,
    events: Vec<Event>,
}

impl Sim {
    /// A microphone, and speakers that are the output for everything.
    fn new() -> Self {
        let mut sim = Self {
            world: Rc::default(),
            events: Vec::new(),
        };
        sim.add(
            "mic",
            "Desk microphone",
            Direction::Input,
            Sound::Steady(0.1),
        );
        sim.add(
            "speakers",
            "Speakers",
            Direction::Output,
            Sound::Steady(0.2),
        );
        let mut world = sim.world.borrow_mut();
        for role in [Role::Default, Role::Communications] {
            world.set_default(Direction::Input, role, "mic");
            world.set_default(Direction::Output, role, "speakers");
        }
        world.changes.clear();
        drop(world);
        sim
    }

    /// Adds a headset and makes it the communications output.
    fn with_headset() -> Self {
        let mut sim = Self::new();
        sim.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
        sim.world.borrow_mut().defaults.insert(
            (Direction::Output, Role::Communications),
            DeviceId("headset".into()),
        );
        sim
    }

    fn add(&mut self, id: &str, name: &str, direction: Direction, sound: Sound) {
        self.world.borrow_mut().add(id, name, direction, sound);
    }

    fn set(&mut self, id: &str, change: impl FnOnce(&mut SimDevice)) {
        change(self.world.borrow_mut().device(id));
    }

    fn at(&mut self, seconds: f64, event: impl FnOnce(&mut World) + 'static) {
        self.events
            .push((Duration::from_secs_f64(seconds), Box::new(event)));
    }
}

impl Audio for Sim {
    type Stream = SimStream;

    fn devices(&mut self) -> Result<Vec<Device>, Failure> {
        let world = self.world.borrow();
        Ok(world.devices.iter().map(|d| d.device.clone()).collect())
    }

    fn default_device(
        &mut self,
        direction: Direction,
        role: Role,
    ) -> Result<Option<DeviceId>, Failure> {
        if self
            .world
            .borrow()
            .hides_defaults
            .contains(&(direction, role))
        {
            return Err(gone());
        }
        Ok(self
            .world
            .borrow()
            .defaults
            .get(&(direction, role))
            .cloned())
    }

    fn open(
        &mut self,
        _direction: Direction,
        role: Role,
        device: &DeviceId,
        settings: &StreamSettings,
    ) -> Result<SimStream, Failure> {
        let mut world = self.world.borrow_mut();
        let open_takes = world.device(&device.0).open_takes;
        world.now += open_takes;
        if let Some(failure) = &world.device(&device.0).refuses {
            return Err(failure.clone());
        }
        world.opened.push((device.clone(), role, *settings));
        let generation = world.device(&device.0).generation;
        Ok(SimStream {
            world: Rc::clone(&self.world),
            device: device.clone(),
            generation,
            read_until: world.now,
            position: 0.0,
            clock_readings: 0,
        })
    }

    fn changes(&mut self) -> Vec<(Duration, Change)> {
        let mut world = self.world.borrow_mut();
        let now = world.now;
        world.changes.extract_if(.., |(at, _)| *at <= now).collect()
    }

    fn now(&self) -> Duration {
        self.world.borrow().now
    }

    fn wait(&mut self, duration: Duration) {
        let mut world = self.world.borrow_mut();
        world.now += duration;
        let now = world.now;
        for (_, event) in self.events.extract_if(.., |(at, _)| *at <= now) {
            event(&mut world);
        }
    }
}

struct SimStream {
    world: Rc<RefCell<World>>,
    device: DeviceId,
    generation: usize,
    read_until: Duration,
    /// In frames, with the fraction that has not filled a frame yet.
    position: f64,
    clock_readings: usize,
}

impl SimStream {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a count of frames, rounded down"
    )]
    fn whole_frames(&self) -> u64 {
        self.position as u64
    }

    fn alive(&self) -> Result<(), Failure> {
        let mut world = self.world.borrow_mut();
        if world.device(&self.device.0).generation == self.generation {
            Ok(())
        } else {
            Err(gone())
        }
    }

    fn reading(&self) -> ClockReading {
        ClockReading {
            position: self.whole_frames(),
            frequency: RATE.into(),
            // As if the PC had been on for a day.
            pc_time: 864_000_000_000 + u64::try_from(self.read_until.as_nanos() / 100).unwrap(),
        }
    }
}

impl Stream for SimStream {
    fn format(&self) -> Format {
        Format {
            rate: RATE,
            channels: 2,
            bits: 32,
            float: true,
            buffer_frames: 96_000,
        }
    }

    fn read(&mut self) -> Result<Option<Packet>, Failure> {
        self.alive()?;
        let (now, sound, ppm, flags) = {
            let mut world = self.world.borrow_mut();
            let now = world.now;
            let device = world.device(&self.device.0);
            (now, device.sound, device.ppm, device.flags)
        };
        let elapsed = now - self.read_until;
        if elapsed.is_zero() {
            return Ok(None);
        }
        let reading = self.reading();
        self.read_until = now;
        let value = match sound {
            Sound::Nothing => return Ok(None),
            Sound::Zeros => 0.0,
            Sound::Steady(value) => value,
        };
        let from = self.whole_frames();
        self.position += elapsed.as_secs_f64() * f64::from(RATE) * (1.0 + ppm / 1e6);
        let frames = self.whole_frames() - from;
        Ok(Some(Packet {
            samples: vec![value; usize::try_from(frames).unwrap()],
            silent: flags[0],
            discontinuity: flags[1],
            reading: (!flags[2]).then_some(reading),
        }))
    }

    fn clock(&mut self) -> Result<ClockReading, Failure> {
        self.alive()?;
        let failing = {
            let mut world = self.world.borrow_mut();
            let device = world.device(&self.device.0);
            let failing = device.failing_readings > 0;
            device.failing_readings = device.failing_readings.saturating_sub(1);
            failing || device.hides_clock
        };
        if failing {
            return Err(Failure {
                code: 0x8000_4001_u32.cast_signed(),
                message: "no clock".into(),
            });
        }
        let mut reading = self.reading();
        self.clock_readings += 1;
        let late = self.world.borrow_mut().device(&self.device.0).late;
        let ahead = self.world.borrow_mut().device(&self.device.0).ahead;
        reading.position = reading.position.saturating_sub(late) + ahead;
        if self.clock_readings.is_multiple_of(2) {
            reading.position += self.world.borrow_mut().device(&self.device.0).jitter;
        }
        Ok(reading)
    }

    fn apps_playing(&mut self) -> Result<usize, Failure> {
        self.alive()?;
        let mut world = self.world.borrow_mut();
        world.app_counts += 1;
        let device = world.device(&self.device.0);
        if device.hides_apps {
            return Err(Failure {
                code: 0x8000_4001_u32.cast_signed(),
                message: "no sessions".into(),
            });
        }
        Ok(device.apps)
    }
}

struct Outcome {
    folder: PathBuf,
    report: String,
}

impl Outcome {
    /// The names of the recordings, sorted.
    fn recordings(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "report.txt")
            .collect();
        names.sort();
        names
    }

    /// The samples in a recording, which must be a mono 16-bit 48 kHz WAV file.
    fn samples(&self, name: &str) -> Vec<i16> {
        let bytes = fs::read(self.folder.join(name)).unwrap();
        let u32_at = |n: usize| u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap()) as usize;
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32_at(4), bytes.len() - 8);
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        // 16-byte format: PCM, 1 channel, 48000 Hz, 96000 bytes/s, 2 bytes a frame, 16 bits.
        assert_eq!(
            &bytes[16..36],
            &[
                16, 0, 0, 0, 1, 0, 1, 0, 0x80, 0xBB, 0, 0, 0, 0x77, 1, 0, 2, 0, 16, 0
            ]
        );
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32_at(40), bytes.len() - 44);
        bytes[44..]
            .as_chunks()
            .0
            .iter()
            .map(|&sample| i16::from_le_bytes(sample))
            .collect()
    }

    /// Checks that a recording holds `seconds` of one value, from its first sample to its last.
    fn assert_steady(&self, name: &str, value: i16, seconds: f64) {
        let samples = self.samples(name);
        let wrong = samples.iter().position(|s| s.abs_diff(value) > 1);
        assert_eq!(wrong, None, "{name} has another value");
        let length = samples.len() as f64 / f64::from(RATE);
        // A read takes 20 ms of sound.
        assert!((length - seconds).abs() < 0.021, "{name} lasts {length} s");
    }

    #[track_caller]
    fn assert_says(&self, text: &str) {
        assert!(
            self.report.contains(text),
            "no {text:?} in:\n{}",
            self.report
        );
    }

    #[track_caller]
    fn assert_does_not_say(&self, text: &str) {
        assert!(!self.report.contains(text), "{text:?} in:\n{}", self.report);
    }
}

impl Drop for Outcome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn temp_folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    env::temp_dir().join(format!("capture-test-{}-{n}", std::process::id()))
}

fn options(seconds: u64) -> Options {
    Options::new(Duration::from_secs(seconds))
}

fn record(mut sim: Sim, options: &Options) -> Outcome {
    let folder = temp_folder();
    run(&mut sim, options, &folder).unwrap();
    let report = fs::read_to_string(folder.join("report.txt")).unwrap();
    Outcome { folder, report }
}

#[test]
fn each_source_goes_to_its_own_file() {
    let outcome = record(Sim::with_headset(), &options(5));

    assert_eq!(
        outcome.recordings(),
        [
            "communications-output-1.wav",
            "default-output-1.wav",
            "microphone-1.wav"
        ]
    );
    outcome.assert_steady("microphone-1.wav", 3277, 5.0);
    outcome.assert_steady("default-output-1.wav", 6553, 5.0);
    outcome.assert_steady("communications-output-1.wav", 9830, 5.0);
}

#[test]
fn outputs_that_are_the_same_device_are_recorded_once() {
    let outcome = record(Sim::new(), &options(5));

    assert_eq!(
        outcome.recordings(),
        ["default-output-1.wav", "microphone-1.wav"]
    );
    outcome.assert_says("communications output: same device as the default output");
}

#[test]
fn the_report_lists_the_devices() {
    let mut sim = Sim::with_headset();
    sim.add("hdmi", "Monitor", Direction::Output, Sound::Nothing);
    sim.set("hdmi", |d| d.device.state = DeviceState::Unplugged);

    let outcome = record(sim, &options(5));

    for line in [
        "device 1: Desk microphone, input, active, default input, communications input",
        "device 2: Speakers, output, active, default output",
        "device 3: Headset, output, active, communications output",
        "device 4: Monitor, output, unplugged",
        "+0:00:00.000 microphone: opened device 1 as recording 1: 48000 Hz, 2 channels, 32-bit float, buffer 2000 ms",
    ] {
        outcome.assert_says(&format!("{line}\n"));
    }
    outcome.assert_says("+0:00:00.000 default output: opened device 2 as recording 1: ");
    outcome.assert_says("+0:00:00.000 communications output: opened device 3 as recording 1: ");
}

#[test]
fn the_report_states_the_usual_stream_settings() {
    let outcome = record(Sim::new(), &options(5));

    outcome.assert_says(
        "share mode: shared\n\
         outputs: captured by loopback\n\
         reading: by timer, every 20 ms\n\
         buffer asked for: 2000 ms\n\
         category: not set\n\
         processing: default\n\
         devices found by: role\n\
         microphone: default input\n\
         recorded: microphone, outputs\n\
         follow default devices: no\n",
    );
}

#[test]
fn the_stream_settings_asked_for_are_used_and_reported() {
    let sim = Sim::new();
    let world = Rc::clone(&sim.world);
    let settings = StreamSettings {
        properties: Some(StreamProperties {
            category: Category::Communications,
            raw: true,
        }),
        by_id: true,
    };

    let outcome = record(
        sim,
        &Options {
            microphone_role: Role::Communications,
            outputs: false,
            follow: true,
            settings,
            ..options(5)
        },
    );

    assert_eq!(
        world.borrow().opened,
        [(DeviceId("mic".into()), Role::Communications, settings)]
    );
    outcome.assert_says(
        "category: communications\n\
         processing: raw\n\
         devices found by: identifier\n\
         microphone: communications input\n\
         recorded: microphone\n\
         follow default devices: yes\n",
    );
    assert_eq!(outcome.recordings(), ["microphone-1.wav"]);
}

#[test]
fn an_existing_folder_is_left_alone() {
    let folder = temp_folder();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("report.txt"), "older").unwrap();

    let result = run(&mut Sim::new(), &options(5), &folder);

    let outcome = Outcome {
        report: fs::read_to_string(folder.join("report.txt")).unwrap(),
        folder,
    };
    assert!(result.is_err());
    assert_eq!(outcome.report, "older");
    assert_eq!(outcome.recordings(), [] as [&str; 0]);
}

#[test]
fn the_report_says_that_no_data_arrives_while_nothing_plays() {
    let mut sim = Sim::new();
    sim.at(10.0, |world| {
        world.device("speakers").sound = Sound::Nothing;
        world.device("speakers").apps = 0;
    });
    sim.at(15.0, |world| {
        world.device("speakers").sound = Sound::Steady(0.2);
        world.device("speakers").apps = 2;
    });

    let outcome = record(sim, &options(20));

    outcome.assert_says(
        "default output, recording 1, device 2\n\
         \x20 lasted 0:00:20.000, with 15.0 s of sound in 750 packets\n\
         \x20 marked silent: 0 packets; after a break: 0; without a valid time: 0\n\
         \x20 no other app playing: 3 s, with 0.0 s of sound; 0 s with sound, 0 s with only zeros, 3 s with no data\n\
         \x20 another app playing: 13 s, with 13.0 s of sound; 13 s with sound, 0 s with only zeros, 0 s with no data\n\
         \x20 an app starting or stopping: 4 s, with 2.0 s of sound; 3 s with sound, 0 s with only zeros, 1 s with no data\n",
    );
    outcome.assert_says("+0:00:11.000 default output: no data for 1 s; other apps playing: 0\n");
    outcome.assert_says("+0:00:15.000 default output: data again\n");
}

#[test]
fn the_report_tells_zeros_from_no_data_while_nothing_plays() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| {
        d.sound = Sound::Zeros;
        d.apps = 0;
    });
    sim.set("mic", |d| d.sound = Sound::Zeros);

    let outcome = record(sim, &options(5));

    outcome.assert_says(
        "  no other app playing: 5 s, with 5.0 s of sound; 0 s with sound, 5 s with only zeros, 0 s with no data\n",
    );
    outcome.assert_says(
        "microphone, recording 1, device 1\n\
         \x20 lasted 0:00:05.000, with 5.0 s of sound in 250 packets\n\
         \x20 marked silent: 0 packets; after a break: 0; without a valid time: 0\n\
         \x20 in all: 5 s, with 5.0 s of sound; 0 s with sound, 5 s with only zeros, 0 s with no data\n",
    );
    outcome.assert_does_not_say("no data for 1 s;");
}

#[test]
fn the_report_counts_what_windows_flags() {
    for (flags, counts) in [
        (
            [true, false, false],
            "250 packets; after a break: 0; without a valid time: 0",
        ),
        (
            [false, true, false],
            "0 packets; after a break: 250; without a valid time: 0",
        ),
        (
            [false, false, true],
            "0 packets; after a break: 0; without a valid time: 250",
        ),
    ] {
        let mut sim = Sim::new();
        sim.set("mic", |d| d.flags = flags);
        let outcome = record(sim, &options(5));
        outcome.assert_says(&format!("  marked silent: {counts}\n"));
    }
}

#[test]
fn the_report_says_when_the_apps_playing_cannot_be_counted() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.hides_apps = true);

    let outcome = record(sim, &options(5));

    let complaint = "default output: cannot count the apps playing: no sessions (0x80004001)\n";
    assert_eq!(outcome.report.matches(complaint).count(), 1);
    outcome.assert_says("  not known whether an app was playing: 5 s, with 5.0 s of sound; ");
}

/// The number just before `unit` on the report's line that starts with `start`, after `heading`.
fn number_before(report: &str, heading: &str, start: &str, unit: &str) -> f64 {
    let section = &report[report.find(heading).unwrap()..];
    let line = section
        .lines()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no {start:?} in:\n{section}"));
    let before = &line[..line.find(unit).unwrap()];
    before.rsplit([' ', '(']).next().unwrap().parse().unwrap()
}

#[test]
fn drift_can_be_calculated_from_the_report() {
    let mut sim = Sim::new();
    sim.set("mic", |d| d.ppm = 120.0);
    sim.set("speakers", |d| d.ppm = -60.0);

    let outcome = record(sim, &options(60));

    // 10 s after it opened, a clock 120 ppm fast has counted 480057.6 frames.
    outcome.assert_says(
        "+0:00:10.000 microphone, recording 1: clock position=480057 frequency=48000 pc-time=864100000000; frames received=480057; last packet position=479097 frequency=48000 pc-time=864099800000\n",
    );
    for (heading, ppm) in [
        ("microphone, recording 1, device 1", 120.0),
        ("default output, recording 1, device 2", -60.0),
    ] {
        for start in [
            "  clock against the PC's",
            "  packet times against the PC's",
        ] {
            for unit in [" ppm in all", " ppm while steady"] {
                let reported = number_before(&outcome.report, heading, start, unit);
                assert!((reported - ppm).abs() < 2.0, "{start}{unit}: {reported}");
            }
            let ms = number_before(&outcome.report, heading, start, " ms in 2 hours");
            assert!((ms - ppm * 7.2).abs() < 10.0, "{start}: {ms}");
        }
    }
}

#[test]
fn a_clock_that_stands_still_does_not_hide_the_drift() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.ppm = 200.0);
    sim.at(25.0, |world| {
        world.device("speakers").sound = Sound::Nothing
    });
    sim.at(35.0, |world| {
        world.device("speakers").sound = Sound::Steady(0.2);
    });

    let outcome = record(sim, &options(60));

    let heading = "default output, recording 1, device 2";
    let start = "  clock against the PC's";
    let in_all = number_before(&outcome.report, heading, start, " ppm in all");
    let steady = number_before(&outcome.report, heading, start, " ppm while steady");
    assert!(in_all < -100_000.0, "{in_all}");
    assert!((steady - 200.0).abs() < 2.0, "{steady}");
    outcome.assert_says("(3 of 5 intervals)");
}

#[test]
fn a_clock_that_never_moves_gives_no_drift() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.sound = Sound::Nothing);

    let outcome = record(sim, &options(20));

    outcome.assert_says("  clock against the PC's: -1000000.0 ppm in all, never steady; 10000.0 ms lost, 0.0 ms gained at most in one\n");
    outcome.assert_says("  packet times against the PC's: too few to tell\n");
}

#[test]
fn the_report_says_when_a_clock_cannot_be_read() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.hides_clock = true);

    let outcome = record(sim, &options(20));

    let complaint = "default output: cannot read the clock: no clock (0x80004001)\n";
    assert_eq!(outcome.report.matches(complaint).count(), 1);
    outcome.assert_says("  clock against the PC's: too few to tell\n");
}

fn following(seconds: u64) -> Options {
    Options {
        follow: true,
        ..options(seconds)
    }
}

#[test]
fn every_device_change_is_reported_with_its_time() {
    let mut sim = Sim::with_headset();
    sim.at(2.0, |world| {
        for change in [
            Change::State {
                device: DeviceId("headset".into()),
                state: DeviceState::Unplugged,
            },
            Change::Removed(DeviceId("headset".into())),
            Change::Default {
                direction: Direction::Output,
                role: Role::Communications,
                device: None,
            },
            Change::State {
                device: DeviceId("who".into()),
                state: DeviceState::Active,
            },
        ] {
            world.announce(change);
        }
    });
    sim.at(3.0, |world| {
        world.add("usb", "USB microphone", Direction::Input, Sound::Zeros);
        world.announce(Change::Added(DeviceId("usb".into())));
        world.set_default(Direction::Input, Role::Default, "usb");
    });

    let outcome = record(sim, &options(5));

    for line in [
        "+0:00:02.000 Windows: device 3 is now unplugged",
        "+0:00:02.000 Windows: device 3 was removed",
        "+0:00:02.000 Windows: there is no communications output now",
        "+0:00:02.000 Windows: an unknown device is now active",
        "+0:00:03.000 device 4: USB microphone, input, active, default input",
        "+0:00:03.000 Windows: device 4 was added",
        "+0:00:03.000 Windows: the default input is now device 4",
    ] {
        outcome.assert_says(&format!("{line}\n"));
    }
}

#[test]
fn without_following_a_lost_device_stays_lost_and_the_rest_goes_on() {
    let mut sim = Sim::new();
    sim.at(2.0, |world| world.unplug("mic"));
    sim.at(4.0, |world| world.plug_in("mic"));

    let outcome = record(sim, &options(6));

    outcome
        .assert_says("+0:00:02.000 microphone: lost device 1: the device is gone (0x88890004)\n");
    outcome.assert_says(
        "microphone, recording 1, device 1\n  lasted 0:00:02.000, with 2.0 s of sound in 99 packets\n",
    );
    assert_eq!(
        outcome.recordings(),
        ["default-output-1.wav", "microphone-1.wav"]
    );
    outcome.assert_steady("microphone-1.wav", 3276, 2.0);
    outcome.assert_steady("default-output-1.wav", 6553, 6.0);
}

#[test]
fn without_following_a_new_default_is_not_recorded() {
    let mut sim = Sim::new();
    sim.at(2.0, |world| {
        world.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
        world.set_default(Direction::Output, Role::Default, "headset");
    });

    let outcome = record(sim, &options(5));

    assert_eq!(
        outcome.recordings(),
        ["default-output-1.wav", "microphone-1.wav"]
    );
    outcome.assert_steady("default-output-1.wav", 6553, 5.0);
}

#[test]
fn following_moves_to_the_new_default() {
    let mut sim = Sim::new();
    sim.at(2.5, |world| {
        world.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
        world.device("headset").open_takes = Duration::from_millis(300);
        for role in [Role::Default, Role::Communications] {
            world.set_default(Direction::Output, role, "headset");
        }
    });

    let outcome = record(sim, &following(5));

    outcome.assert_says("+0:00:02.500 default output: leaving device 2\n");
    outcome.assert_says("+0:00:02.800 default output: opened device 3 as recording 2: ");
    outcome.assert_says(
        "+0:00:02.820 default output: first data, 0.320 s after the last of recording 1\n",
    );
    assert_eq!(
        outcome.recordings(),
        [
            "default-output-1.wav",
            "default-output-2.wav",
            "microphone-1.wav"
        ]
    );
    outcome.assert_steady("default-output-1.wav", 6553, 2.5);
    outcome.assert_steady("default-output-2.wav", 9830, 2.2);
    outcome.assert_steady("microphone-1.wav", 3276, 5.0);
    outcome.assert_says("default output, recording 1, device 2\n  lasted 0:00:02.500");
    outcome.assert_says("default output, recording 2, device 3\n  lasted 0:00:02.200");
}

#[test]
fn following_picks_a_lost_device_up_when_it_returns() {
    let mut sim = Sim::new();
    sim.at(2.0, |world| world.unplug("mic"));
    sim.at(5.0, |world| world.plug_in("mic"));

    let outcome = record(sim, &following(8));

    outcome
        .assert_says("+0:00:02.000 microphone: lost device 1: the device is gone (0x88890004)\n");
    let complaint = "microphone: could not open device 1: the device is gone (0x88890004)\n";
    assert_eq!(outcome.report.matches(complaint).count(), 1);
    outcome.assert_says("+0:00:05.000 microphone: opened device 1 as recording 2");
    outcome.assert_steady("microphone-1.wav", 3276, 2.0);
    outcome.assert_steady("microphone-2.wav", 3276, 3.0);
}

#[test]
fn following_moves_to_the_default_that_replaces_a_lost_device() {
    let mut sim = Sim::new();
    sim.add(
        "usb",
        "USB microphone",
        Direction::Input,
        Sound::Steady(0.4),
    );
    // Windows may be slower to name the new default than the device is to die.
    sim.at(2.0, |world| world.unplug("mic"));
    sim.at(3.0, |world| {
        world.set_default(Direction::Input, Role::Default, "usb");
    });

    let outcome = record(sim, &following(6));

    outcome.assert_steady("microphone-1.wav", 3276, 2.0);
    outcome.assert_steady("microphone-2.wav", 13107, 3.0);
}

#[test]
fn following_records_the_communications_output_only_while_it_is_another_device() {
    let mut sim = Sim::new();
    sim.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Communications, "headset");
    });
    sim.at(4.0, |world| {
        world.set_default(Direction::Output, Role::Default, "headset");
    });

    let outcome = record(sim, &following(6));

    outcome.assert_steady("communications-output-1.wav", 9830, 2.0);
    outcome.assert_steady("default-output-1.wav", 6553, 4.0);
    outcome.assert_steady("default-output-2.wav", 9830, 2.0);
    assert_eq!(outcome.recordings().len(), 4);
    let same = "communications output: same device as the default output\n";
    assert_eq!(outcome.report.matches(same).count(), 2);
}

#[test]
fn following_checks_once_a_second_for_a_change_that_windows_does_not_announce() {
    let mut sim = Sim::new();
    sim.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
    sim.at(2.5, |world| {
        world.set_default(Direction::Output, Role::Default, "headset");
        world.changes.clear();
    });

    let outcome = record(sim, &following(6));

    outcome.assert_steady("default-output-1.wav", 6553, 3.0);
    outcome.assert_steady("default-output-2.wav", 9830, 3.0);
}

#[test]
fn a_source_without_a_device_is_reported_and_the_rest_recorded() {
    let sim = Sim::new();
    sim.world
        .borrow_mut()
        .defaults
        .remove(&(Direction::Input, Role::Default));

    let outcome = record(sim, &options(5));

    outcome.assert_says("+0:00:00.000 microphone: there is no such device\n");
    assert_eq!(outcome.recordings(), ["default-output-1.wav"]);
}

#[test]
fn a_pause_of_the_tool_itself_is_reported() {
    let mut sim = Sim::new();
    sim.add(
        "slow",
        "Slow headset",
        Direction::Output,
        Sound::Steady(0.3),
    );
    sim.set("slow", |d| d.open_takes = Duration::from_millis(2500));
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Default, "slow");
    });

    let outcome = record(sim, &following(6));

    outcome.assert_says(
        "+0:00:04.520 this tool did not read for 2520 ms, so breaks here may be its own\n",
    );
    assert_eq!(outcome.report.matches("did not read").count(), 1);
}

#[test]
fn the_report_holds_no_file_names_or_identifiers() {
    let mut sim = Sim::with_headset();
    sim.at(2.0, |world| world.unplug("headset"));
    sim.at(3.0, |world| {
        world.add("{id-5}", "USB", Direction::Input, Sound::Nothing);
        world.set_default(Direction::Input, Role::Default, "{id-5}");
    });

    let outcome = record(sim, &following(20));

    let folder = outcome.folder.file_name().unwrap().to_str().unwrap();
    for private in [".wav", "report.txt", folder, "{id-5}", "/", "\\"] {
        outcome.assert_does_not_say(private);
    }
}

#[test]
fn a_run_that_is_cut_short_leaves_its_report_and_all_but_10_seconds() {
    let folder = temp_folder();
    let copy = temp_folder();
    let (from, to) = (folder.clone(), copy.clone());
    let mut sim = Sim::new();
    sim.at(19.0, move |_| {
        fs::create_dir(&to).unwrap();
        for name in ["report.txt", "microphone-1.wav"] {
            fs::copy(from.join(name), to.join(name)).unwrap();
        }
    });

    run(&mut sim, &options(20), &folder).unwrap();

    let _whole = Outcome {
        report: String::new(),
        folder,
    };
    let cut = Outcome {
        report: fs::read_to_string(copy.join("report.txt")).unwrap(),
        folder: copy,
    };
    cut.assert_says("+0:00:10.000 microphone, recording 1: clock ");
    // The header counts the sound up to the last time it was brought up to date.
    let path = cut.folder.join("microphone-1.wav");
    let mut bytes = fs::read(&path).unwrap();
    let declared = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
    bytes.truncate(44 + declared);
    fs::write(path, bytes).unwrap();
    cut.assert_steady("microphone-1.wav", 3276, 10.0);
}

#[test]
fn a_change_announced_during_a_pause_keeps_its_own_time() {
    let mut sim = Sim::new();
    sim.add(
        "slow",
        "Slow headset",
        Direction::Output,
        Sound::Steady(0.3),
    );
    sim.set("slow", |d| d.open_takes = Duration::from_millis(2500));
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Default, "slow");
        let state = Change::State {
            device: DeviceId("mic".into()),
            state: DeviceState::Active,
        };
        world.changes.push((Duration::from_secs(3), state));
    });

    let outcome = record(sim, &following(6));

    outcome.assert_says("+0:00:03.000 Windows: device 1 is now active\n");
}

#[test]
fn a_pause_at_the_start_is_reported() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.open_takes = Duration::from_millis(2500));

    let outcome = record(sim, &options(6));

    outcome.assert_says("+0:00:02.520 this tool did not read for 2520 ms");
    assert_eq!(outcome.report.matches("did not read").count(), 1);
}

#[test]
fn a_pause_that_outlasts_the_run_is_reported_and_its_sound_kept() {
    let mut sim = Sim::new();
    sim.add(
        "slow",
        "Slow headset",
        Direction::Output,
        Sound::Steady(0.3),
    );
    sim.set("slow", |d| d.open_takes = Duration::from_millis(1500));
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Default, "slow");
    });

    let outcome = record(sim, &following(3));

    outcome.assert_says("+0:00:03.520 this tool did not read for 1520 ms");
    outcome.assert_steady("microphone-1.wav", 3276, 3.52);
}

#[test]
fn each_break_that_windows_marks_is_reported_with_its_time() {
    let mut sim = Sim::new();
    sim.at(2.0, |world| world.device("mic").flags[1] = true);
    sim.at(2.02, |world| world.device("mic").flags[1] = false);

    let outcome = record(sim, &options(5));

    outcome.assert_says("+0:00:02.000 microphone: Windows marks a break in the sound\n");
    assert_eq!(outcome.report.matches("marks a break").count(), 1);
}

#[test]
fn many_breaks_do_not_flood_the_report() {
    let mut sim = Sim::new();
    sim.set("mic", |d| d.flags[1] = true);

    let outcome = record(sim, &options(5));

    assert_eq!(outcome.report.matches("marks a break").count(), 100);
    let last = "microphone: later breaks in recording 1 are only counted\n";
    assert_eq!(outcome.report.matches(last).count(), 1);
}

#[test]
fn an_app_that_plays_within_one_second_does_not_count_as_nothing_playing() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| {
        d.sound = Sound::Nothing;
        d.apps = 0;
    });
    sim.at(2.42, |world| {
        world.device("speakers").sound = Sound::Steady(0.2);
        world.device("speakers").apps = 1;
    });
    sim.at(2.52, |world| {
        world.device("speakers").sound = Sound::Nothing;
        world.device("speakers").apps = 0;
    });

    let outcome = record(sim, &options(5));

    outcome.assert_says(
        "  no other app playing: 3 s, with 0.0 s of sound; 0 s with sound, 0 s with only zeros, 3 s with no data\n",
    );
    outcome.assert_says(
        "  an app starting or stopping: 2 s, with 0.1 s of sound; 1 s with sound, 0 s with only zeros, 1 s with no data\n",
    );
}

#[test]
fn a_jittery_clock_is_still_steady() {
    let mut sim = Sim::new();
    // 20 ms.
    sim.set("mic", |d| d.jitter = 960);

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let steady = number_before(&outcome.report, heading, start, " of 5 intervals");
    assert!((steady - 5.0).abs() < 0.1, "{steady} steady intervals");
}

#[test]
fn a_recording_goes_on_while_windows_cannot_name_the_default() {
    let mut sim = Sim::with_headset();
    for outage in [2.0, 4.0] {
        sim.at(outage, |world| {
            world.hides_defaults = vec![
                (Direction::Input, Role::Default),
                (Direction::Output, Role::Default),
                (Direction::Output, Role::Communications),
            ];
        });
        sim.at(outage + 1.0, |world| world.hides_defaults.clear());
    }

    let outcome = record(sim, &following(6));

    assert_eq!(outcome.recordings().len(), 3);
    outcome.assert_steady("microphone-1.wav", 3276, 6.0);
    outcome.assert_steady("default-output-1.wav", 6553, 6.0);
    outcome.assert_steady("communications-output-1.wav", 9830, 6.0);
    let complaint = "microphone: cannot tell which device it is: the device is gone (0x88890004)\n";
    assert_eq!(outcome.report.matches(complaint).count(), 2);
}

#[test]
fn a_recording_that_cannot_be_created_does_not_end_the_run() {
    let folder = temp_folder();
    let in_the_way = folder.join("default-output-2.wav");
    let mut sim = Sim::new();
    sim.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
    sim.at(2.0, move |world| {
        fs::write(in_the_way, "older").unwrap();
        world.set_default(Direction::Output, Role::Default, "headset");
    });

    run(&mut sim, &following(5), &folder).unwrap();

    let outcome = Outcome {
        report: fs::read_to_string(folder.join("report.txt")).unwrap(),
        folder,
    };
    outcome.assert_says("default output: cannot write recording 2, so only the report goes on: ");
    outcome.assert_says("default output, recording 2, device 3\n  lasted 0:00:03.000");
    outcome.assert_steady("default-output-1.wav", 6553, 2.0);
    outcome.assert_steady("microphone-1.wav", 3276, 5.0);
    let left = fs::read_to_string(outcome.folder.join("default-output-2.wav")).unwrap();
    assert_eq!(left, "older");
}

#[test]
fn the_whole_report_of_a_short_run() {
    let mut sim = Sim::new();
    sim.at(1.0, |world| world.unplug("mic"));

    let outcome = record(sim, &options(2));

    let first_line = format!(
        "Meeting Recorder capture test {}, {}\n",
        env!("CARGO_PKG_VERSION"),
        env::consts::ARCH
    );
    assert_eq!(
        outcome.report,
        first_line
            + "
Stream settings
share mode: shared
outputs: captured by loopback
reading: by timer, every 20 ms
buffer asked for: 2000 ms
category: not set
processing: default
devices found by: role
microphone: default input
recorded: microphone, outputs
follow default devices: no

Devices
device 1: Desk microphone, input, active, default input, communications input
device 2: Speakers, output, active, default output, communications output

Recording
+0:00:00.000 microphone: opened device 1 as recording 1: 48000 Hz, 2 channels, 32-bit float, buffer 2000 ms
+0:00:00.000 default output: opened device 2 as recording 1: 48000 Hz, 2 channels, 32-bit float, buffer 2000 ms
+0:00:00.000 communications output: same device as the default output
+0:00:00.000 microphone, recording 1: clock position=0 frequency=48000 pc-time=864000000000; frames received=0; last packet unknown
+0:00:00.000 default output, recording 1: clock position=0 frequency=48000 pc-time=864000000000; frames received=0; last packet unknown
+0:00:01.000 microphone: lost device 1: the device is gone (0x88890004)
+0:00:01.000 Windows: device 1 is now unplugged

Summary
microphone, recording 1, device 1
  lasted 0:00:01.000, with 1.0 s of sound in 49 packets
  marked silent: 0 packets; after a break: 0; without a valid time: 0
  clock against the PC's: too few to tell
  packet times against the PC's: too few to tell
default output, recording 1, device 2
  lasted 0:00:02.000, with 2.0 s of sound in 100 packets
  marked silent: 0 packets; after a break: 0; without a valid time: 0
  another app playing: 2 s, with 2.0 s of sound; 2 s with sound, 0 s with only zeros, 0 s with no data
  clock against the PC's: too few to tell
  packet times against the PC's: too few to tell
"
    );
}

#[test]
fn a_clock_that_starts_late_does_not_change_the_drift() {
    let mut sim = Sim::new();
    sim.set("mic", |d| {
        d.ppm = 100.0;
        // 40 ms.
        d.late = 1920;
    });

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    for unit in [" ppm in all", " ppm while steady"] {
        let ppm = number_before(&outcome.report, heading, start, unit);
        assert!((ppm - 100.0).abs() < 2.0, "{ppm}{unit}");
    }
}

#[test]
fn a_short_stop_of_the_clock_shows_as_a_step() {
    let mut sim = Sim::new();
    sim.at(25.0, |world| world.device("mic").sound = Sound::Nothing);
    sim.at(25.04, |world| {
        world.device("mic").sound = Sound::Steady(0.1);
    });

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let step = number_before(&outcome.report, heading, start, " ms lost");
    assert!((step - 40.0).abs() < 0.1, "{step} ms");
    let steady = number_before(&outcome.report, heading, start, " of 5 intervals");
    assert!((steady - 5.0).abs() < 0.1, "{steady} steady intervals");
    let heading = "default output, recording 1, device 2";
    let step = number_before(&outcome.report, heading, start, " ms lost");
    assert!(step.abs() < 0.1, "{step} ms");
}

#[test]
fn sound_that_arrives_after_its_app_stopped_does_not_count_as_nothing_playing() {
    let mut sim = Sim::new();
    sim.at(1.96, |world| world.device("speakers").apps = 0);
    sim.at(2.06, |world| {
        world.device("speakers").sound = Sound::Nothing
    });

    let outcome = record(sim, &options(5));

    outcome.assert_says(
        "  no other app playing: 2 s, with 0.0 s of sound; 0 s with sound, 0 s with only zeros, 2 s with no data\n",
    );
    outcome
        .assert_says("  an app starting or stopping: 2 s, with 1.0 s of sound; 2 s with sound, ");
}

#[test]
fn a_second_whose_apps_are_known_only_in_part_is_not_known() {
    let mut sim = Sim::new();
    sim.at(2.3, |world| world.device("speakers").hides_apps = true);
    sim.at(2.5, |world| world.device("speakers").hides_apps = false);

    let outcome = record(sim, &options(5));

    // Sound can arrive late, so the second after it is not known either.
    outcome.assert_says("  not known whether an app was playing: 2 s, with 2.0 s of sound; ");
    outcome.assert_says("  another app playing: 3 s, with 3.0 s of sound; ");
}

#[test]
fn an_output_is_not_recorded_twice_while_windows_cannot_name_one_default() {
    let mut sim = Sim::with_headset();
    sim.at(2.0, |world| {
        world
            .hides_defaults
            .push((Direction::Output, Role::Default));
        world.set_default(Direction::Output, Role::Communications, "speakers");
    });

    let outcome = record(sim, &following(5));

    outcome.assert_steady("default-output-1.wav", 6553, 5.0);
    outcome.assert_steady("communications-output-1.wav", 9830, 2.0);
    assert_eq!(outcome.recordings().len(), 3);
}

#[test]
fn a_stop_of_over_50_ms_is_left_out_of_the_steady_drift() {
    let mut sim = Sim::new();
    sim.at(25.0, |world| world.device("mic").sound = Sound::Nothing);
    sim.at(25.06, |world| {
        world.device("mic").sound = Sound::Steady(0.1);
    });

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let steady = number_before(&outcome.report, heading, start, " ppm while steady");
    assert!(steady.abs() < 2.0, "{steady} ppm");
    let intervals = number_before(&outcome.report, heading, start, " of 5 intervals");
    assert!((intervals - 4.0).abs() < 0.1, "{intervals}");
}

#[test]
fn the_apps_playing_are_counted_ten_times_a_second() {
    let sim = Sim::new();
    let world = Rc::clone(&sim.world);

    record(sim, &options(5));

    // Once more when the output is opened.
    assert_eq!(world.borrow().app_counts, 51);
}

#[test]
fn times_are_in_hours_minutes_and_seconds() {
    let mut sim = Sim::new();
    sim.set("speakers", |d| d.sound = Sound::Nothing);
    sim.at(1.0, |world| world.now += Duration::from_millis(7_383_560));

    let outcome = record(
        sim,
        &Options {
            microphone: false,
            ..options(5)
        },
    );

    outcome.assert_says("+2:03:04.560 this tool did not read for 7383580 ms, ");
}

#[test]
fn a_packet_is_compared_with_the_clock_only_once() {
    let mut sim = Sim::new();
    sim.at(25.0, |world| world.device("mic").sound = Sound::Nothing);

    let outcome = record(sim, &options(60));

    // The last packet stays the same from 30 s on.
    let heading = "microphone, recording 1, device 1";
    let start = "  packet times against the PC's";
    let intervals = number_before(&outcome.report, heading, start, " intervals)");
    assert!((intervals - 2.0).abs() < 0.1, "{intervals} intervals");
}

#[test]
fn a_late_start_does_not_change_the_drift_when_opening_takes_time() {
    let mut sim = Sim::new();
    for id in ["mic", "speakers"] {
        sim.set(id, |d| {
            d.ppm = 100.0;
            // 40 ms.
            d.late = 1920;
            // As on a PC, time passes between opening the first device and reading its clock.
            d.open_takes = Duration::from_millis(1);
        });
    }

    let outcome = record(sim, &options(60));

    for heading in [
        "microphone, recording 1, device 1",
        "default output, recording 1, device 2",
    ] {
        for unit in [" ppm in all", " ppm while steady"] {
            let start = "  clock against the PC's";
            let ppm = number_before(&outcome.report, heading, start, unit);
            assert!((ppm - 100.0).abs() < 2.0, "{heading}: {ppm}{unit}");
        }
    }
}

#[test]
fn a_late_start_after_a_change_does_not_change_the_drift() {
    let mut sim = Sim::new();
    sim.add("headset", "Headset", Direction::Output, Sound::Steady(0.3));
    sim.set("headset", |d| {
        d.ppm = 100.0;
        d.late = 1920;
        d.open_takes = Duration::from_millis(1);
    });
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Default, "headset");
    });

    let outcome = record(sim, &following(60));

    let heading = "default output, recording 2, device 3";
    let start = "  clock against the PC's";
    for unit in [" ppm in all", " ppm while steady"] {
        let ppm = number_before(&outcome.report, heading, start, unit);
        assert!((ppm - 100.0).abs() < 2.0, "{ppm}{unit}");
    }
    // Read at 12, 22, 32, 42 and 52 s. What was read at 2 s does not count.
    for start in [start, "  packet times against the PC's"] {
        let steady = number_before(&outcome.report, heading, start, " of 4 intervals");
        assert!((steady - 4.0).abs() < 0.1, "{start}: {steady}");
    }
}

#[test]
fn a_clock_is_steady_up_to_half_a_percent() {
    for (ppm, steady) in [
        (4900.0, true),
        (-4900.0, true),
        (5100.0, false),
        (-5100.0, false),
    ] {
        let mut sim = Sim::new();
        sim.set("mic", |d| d.ppm = ppm);

        let outcome = record(sim, &options(60));

        let mut lines = outcome.report.lines();
        lines.find(|line| *line == "microphone, recording 1, device 1");
        let line = lines
            .find(|line| line.starts_with("  clock against the PC's"))
            .unwrap();
        assert_eq!(line.contains("(5 of 5 intervals)"), steady, "{ppm}: {line}");
        assert_eq!(line.contains("never steady"), !steady, "{ppm}: {line}");
    }
}

#[test]
fn a_jump_of_the_clock_shows_as_the_most_it_gained() {
    let mut sim = Sim::new();
    // 20 ms, and later 40 ms more.
    sim.at(25.0, |world| world.device("mic").ahead = 960);
    sim.at(45.0, |world| world.device("mic").ahead = 2880);

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let gained = number_before(&outcome.report, heading, start, " ms gained at most");
    assert!((gained - 40.0).abs() < 0.1, "{gained} ms");
    let lost = number_before(&outcome.report, heading, start, " ms lost");
    assert!(lost.abs() < 0.1, "{lost} ms");
}

#[test]
fn the_most_a_clock_lost_is_not_the_sum() {
    let mut sim = Sim::new();
    for stop in [25.0, 45.0] {
        sim.at(stop, |world| world.device("mic").sound = Sound::Nothing);
        sim.at(stop + 0.04, |world| {
            world.device("mic").sound = Sound::Steady(0.1);
        });
    }

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let lost = number_before(&outcome.report, heading, start, " ms lost");
    assert!((lost - 40.0).abs() < 0.1, "{lost} ms");
}

#[test]
fn a_pause_does_not_add_short_clock_intervals() {
    let mut sim = Sim::new();
    sim.add(
        "slow",
        "Slow headset",
        Direction::Output,
        Sound::Steady(0.3),
    );
    sim.set("slow", |d| d.open_takes = Duration::from_secs(25));
    sim.at(12.0, |world| {
        world.set_default(Direction::Output, Role::Default, "slow");
    });

    let outcome = record(sim, &following(60));

    // Read at 10, 37.02, 47.02 and 57.02 s.
    let lines = outcome.report.lines();
    let clocks = lines.filter(|line| line.contains(" microphone, recording 1: clock "));
    let times: Vec<&str> = clocks.map(|line| &line[..12]).collect();
    assert_eq!(
        times,
        [
            "+0:00:00.000",
            "+0:00:10.000",
            "+0:00:37.020",
            "+0:00:47.020",
            "+0:00:57.020"
        ]
    );
}

#[test]
fn one_failed_clock_reading_is_passed_over() {
    let mut sim = Sim::new();
    sim.set("mic", |d| d.ppm = 100.0);
    sim.at(25.0, |world| world.device("mic").failing_readings = 1);

    let outcome = record(sim, &options(60));

    let heading = "microphone, recording 1, device 1";
    let start = "  clock against the PC's";
    let ppm = number_before(&outcome.report, heading, start, " ppm while steady");
    assert!((ppm - 100.0).abs() < 2.0, "{ppm} ppm");
    let steady = number_before(&outcome.report, heading, start, " of 4 intervals");
    assert!((steady - 4.0).abs() < 0.1, "{steady} steady intervals");
}

#[test]
fn sound_during_a_pause_of_the_tool_does_not_count_as_nothing_playing() {
    let mut sim = Sim::new();
    sim.add("slow", "Slow headset", Direction::Output, Sound::Nothing);
    sim.set("slow", |d| {
        d.open_takes = Duration::from_millis(600);
        d.apps = 0;
    });
    sim.set("speakers", |d| d.apps = 0);
    sim.at(2.0, |world| {
        world.set_default(Direction::Output, Role::Communications, "slow");
    });
    sim.at(2.66, |world| {
        world.device("speakers").sound = Sound::Nothing
    });

    let outcome = record(sim, &following(6));

    let report = &outcome.report;
    let section = &report[report
        .find("default output, recording 1, device 2")
        .unwrap()..];
    let quiet = section
        .lines()
        .find(|line| line.starts_with("  no other app playing"))
        .unwrap();
    // The seconds from 2 to 4 hold the pause and what may arrive late because of it.
    assert_eq!(
        quiet,
        "  no other app playing: 4 s, with 2.0 s of sound; 2 s with sound, 0 s with only zeros, 2 s with no data"
    );
    let unknown = section
        .lines()
        .find(|line| line.starts_with("  not known whether an app was playing"))
        .unwrap();
    assert!(unknown.contains(" 2 s, with 0.6 s of sound"), "{unknown}");
}

#[test]
fn a_failed_count_as_an_app_stops_does_not_make_late_sound_count_as_nothing_playing() {
    let mut sim = Sim::new();
    sim.at(1.96, |world| {
        world.device("speakers").hides_apps = false;
        world.device("speakers").apps = 0;
    });
    sim.at(1.86, |world| world.device("speakers").hides_apps = true);
    sim.at(2.06, |world| {
        world.device("speakers").sound = Sound::Nothing
    });

    let outcome = record(sim, &options(5));

    outcome.assert_says(
        "  no other app playing: 2 s, with 0.0 s of sound; 0 s with sound, 0 s with only zeros, 2 s with no data\n",
    );
    outcome.assert_says("  not known whether an app was playing: 2 s, with 1.0 s of sound; ");
}

#[test]
fn a_count_that_fails_as_a_second_ends_leaves_the_next_two_not_known() {
    let mut sim = Sim::new();
    sim.at(1.92, |world| world.device("speakers").hides_apps = true);
    sim.at(2.04, |world| world.device("speakers").hides_apps = false);

    let outcome = record(sim, &options(6));

    outcome.assert_says("  not known whether an app was playing: 3 s, with 3.0 s of sound; ");
    outcome.assert_says("  another app playing: 3 s, with 3.0 s of sound; ");
}
