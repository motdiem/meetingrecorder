use std::time::Duration;

use engine::capture::{
    Change, ClockReading, Device, DeviceId, Direction, Failure, Format, Packet, Role,
    StreamSettings,
};

/// The PC's devices and time. Tests simulate them.
pub trait Audio {
    type Stream: Stream;

    fn devices(&mut self) -> Result<Vec<Device>, Failure>;

    /// `None` when there is no such device.
    fn default_device(
        &mut self,
        direction: Direction,
        role: Role,
    ) -> Result<Option<DeviceId>, Failure>;

    /// Opens and starts capturing `device`, which is the default for `role`.
    fn open(
        &mut self,
        direction: Direction,
        role: Role,
        device: &DeviceId,
        settings: &StreamSettings,
    ) -> Result<Self::Stream, Failure>;

    /// What was announced since the last call, and when.
    fn changes(&mut self) -> Vec<(Duration, Change)>;

    /// Time since the recording began.
    fn now(&self) -> Duration;

    fn wait(&mut self, duration: Duration);
}

/// One device being captured, until it is dropped.
pub trait Stream {
    fn format(&self) -> Format;

    /// `None` when nothing is waiting. After a failure, the stream is dead.
    fn read(&mut self) -> Result<Option<Packet>, Failure>;

    fn clock(&mut self) -> Result<ClockReading, Failure>;

    /// How many other processes have a running stream on this output.
    fn apps_playing(&mut self) -> Result<usize, Failure>;
}
