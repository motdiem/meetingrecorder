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
    Category, Change, ClockReading, Device, DeviceId, DeviceState, Direction, Failure, Format, Packet, Role,
    StreamSettings,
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
    /// How much faster than the PC's clock this device runs, in parts per million.
    ppm: f64,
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
    changes: Vec<Change>,
    opened: Vec<(DeviceId, Role, StreamSettings)>,
}

impl World {
    fn device(&mut self, id: &str) -> &mut SimDevice {
        self.devices
            .iter_mut()
            .find(|d| d.device.id.0 == id)
            .unwrap()
    }

    fn set_default(&mut self, direction: Direction, role: Role, id: &str) {
        let id = DeviceId(id.into());
        self.defaults.insert((direction, role), id.clone());
        self.changes.push(Change::Default {
            direction,
            role,
            device: Some(id),
        });
    }

    fn unplug(&mut self, id: &str) {
        self.device(id).generation += 1;
        self.device(id).refuses = Some(gone());
        self.changes.push(Change::State {
            device: DeviceId(id.into()),
            state: DeviceState::Unplugged,
        });
    }

    fn plug_in(&mut self, id: &str) {
        self.device(id).refuses = None;
        self.changes.push(Change::State {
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
        sim.add("mic", "Desk microphone", Direction::Input, Sound::Steady(0.1));
        sim.add("speakers", "Speakers", Direction::Output, Sound::Steady(0.2));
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
        self.world.borrow_mut().devices.push(SimDevice {
            device: Device {
                id: DeviceId(id.into()),
                name: name.into(),
                direction,
                state: DeviceState::Active,
            },
            sound,
            apps: 1,
            ppm: 0.0,
            refuses: None,
            open_takes: Duration::ZERO,
            generation: 0,
        });
    }

    fn set(&mut self, id: &str, change: impl FnOnce(&mut SimDevice)) {
        change(self.world.borrow_mut().device(id));
    }

    fn at(&mut self, seconds: u64, event: impl FnOnce(&mut World) + 'static) {
        self.events
            .push((Duration::from_secs(seconds), Box::new(event)));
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
        Ok(self.world.borrow().defaults.get(&(direction, role)).cloned())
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
        })
    }

    fn changes(&mut self) -> Vec<Change> {
        self.world.borrow_mut().changes.drain(..).collect()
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
}

impl SimStream {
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
            position: self.position as u64,
            frequency: RATE.into(),
            // As if the PC had been on for a day.
            pc_time: 864_000_000_000 + (self.read_until.as_nanos() / 100) as u64,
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
        let (now, sound, ppm) = {
            let mut world = self.world.borrow_mut();
            let now = world.now;
            let device = world.device(&self.device.0);
            (now, device.sound, device.ppm)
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
        let from = self.position as u64;
        self.position += elapsed.as_secs_f64() * f64::from(RATE) * (1.0 + ppm / 1e6);
        let frames = self.position as u64 - from;
        Ok(Some(Packet {
            samples: vec![value; usize::try_from(frames).unwrap()],
            silent: false,
            discontinuity: false,
            reading: Some(reading),
        }))
    }

    fn clock(&mut self) -> Result<ClockReading, Failure> {
        self.alive()?;
        Ok(self.reading())
    }

    fn apps_playing(&mut self) -> Result<usize, Failure> {
        self.alive()?;
        Ok(self.world.borrow_mut().device(&self.device.0).apps)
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
            &[16, 0, 0, 0, 1, 0, 1, 0, 0x80, 0xBB, 0, 0, 0, 0x77, 1, 0, 2, 0, 16, 0]
        );
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32_at(40), bytes.len() - 44);
        bytes[44..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    /// Checks that a recording holds `seconds` of one value, from its first sample to its last.
    fn assert_steady(&self, name: &str, value: i16, seconds: f64) {
        let samples = self.samples(name);
        let wrong = samples.iter().position(|s| s.abs_diff(value) > 1);
        assert_eq!(wrong, None, "{name} has another value");
        let length = samples.len() as f64 / f64::from(RATE);
        assert!((length - seconds).abs() < 0.1, "{name} lasts {length} s");
    }

    #[track_caller]
    fn assert_says(&self, text: &str) {
        assert!(self.report.contains(text), "no {text:?} in:\n{}", self.report);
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
        category: Some(Category::Communications),
        raw: true,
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
