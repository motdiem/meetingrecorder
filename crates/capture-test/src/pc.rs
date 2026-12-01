use std::{
    thread,
    time::{Duration, Instant},
};

use capture_test::{Audio, Stream};
use engine::capture::{
    Change, ClockReading, Device, DeviceId, Direction, Failure, Format, Packet, Role,
    StreamSettings,
    wasapi::{Capture, Devices},
};

/// The real devices and time.
pub struct Pc {
    devices: Devices,
    start: Instant,
}

impl Pc {
    pub fn new() -> Result<Self, Failure> {
        Ok(Self {
            devices: Devices::new()?,
            start: Instant::now(),
        })
    }
}

impl Audio for Pc {
    type Stream = PcStream;

    fn devices(&mut self) -> Result<Vec<Device>, Failure> {
        self.devices.list()
    }

    fn default_device(
        &mut self,
        direction: Direction,
        role: Role,
    ) -> Result<Option<DeviceId>, Failure> {
        self.devices.default_device(direction, role)
    }

    fn open(
        &mut self,
        direction: Direction,
        role: Role,
        device: &DeviceId,
        settings: &StreamSettings,
    ) -> Result<PcStream, Failure> {
        self.devices
            .open(direction, role, device, settings)
            .map(PcStream)
    }

    fn changes(&mut self) -> Vec<(Duration, Change)> {
        self.devices
            .changes()
            .into_iter()
            .map(|(at, change)| (at.saturating_duration_since(self.start), change))
            .collect()
    }

    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn wait(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

pub struct PcStream(Capture);

impl Stream for PcStream {
    fn format(&self) -> Format {
        self.0.format()
    }

    fn read(&mut self) -> Result<Option<Packet>, Failure> {
        self.0.read()
    }

    fn clock(&mut self) -> Result<ClockReading, Failure> {
        self.0.clock()
    }

    fn apps_playing(&mut self) -> Result<usize, Failure> {
        self.0.apps_playing()
    }
}
