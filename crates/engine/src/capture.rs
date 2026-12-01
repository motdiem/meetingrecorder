//! Shared-mode capture of microphones and of what outputs play.
//!
//! What describes devices and sound is here, and compiles everywhere. [`wasapi`] gets it from
//! Windows.

#[cfg(windows)]
pub mod wasapi;

use std::{fmt, time::Duration};

/// How much sound Windows is asked to keep between reads.
pub const BUFFER: Duration = Duration::from_secs(2);

/// Windows' name for an endpoint. It is compared, never parsed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Input,
    Output,
}

/// What a default device is the default for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Ordinary sound: the Windows "console" role.
    Default,
    /// Calls.
    Communications,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceState {
    Active,
    Disabled,
    NotPresent,
    Unplugged,
}

#[derive(Clone, Debug)]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    pub direction: Direction,
    pub state: DeviceState,
}

/// Something Windows announced about a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Default {
        direction: Direction,
        role: Role,
        device: Option<DeviceId>,
    },
    State {
        device: DeviceId,
        state: DeviceState,
    },
    Added(DeviceId),
    Removed(DeviceId),
}

/// The stream category given to Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Other,
    Communications,
    Media,
    Speech,
}

/// How to ask Windows for a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamSettings {
    /// `None` tells Windows nothing about the stream.
    pub properties: Option<StreamProperties>,
    /// Get the device by its identifier instead of by its role.
    pub by_id: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamProperties {
    pub category: Category,
    /// Ask for sound that Windows and the driver have not processed.
    pub raw: bool,
}

/// The shared-mode format a device is captured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub float: bool,
    /// How much sound Windows keeps between reads, in frames.
    pub buffer_frames: u32,
}

/// Sound captured from one device. Channels are averaged into one.
#[derive(Clone, Debug)]
pub struct Packet {
    pub samples: Vec<f32>,
    /// Windows says to treat the packet as silence, so the samples are zeros.
    pub silent: bool,
    /// Windows says that this packet does not follow the one before it. Sound is missing, or
    /// the stream has just started or resumed.
    pub discontinuity: bool,
    /// Where the first frame is in the stream, and when it was captured. `None` when Windows
    /// marks it as wrong.
    pub reading: Option<ClockReading>,
}

/// A device's clock compared with the PC's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockReading {
    /// In units of `frequency` per second.
    pub position: u64,
    pub frequency: u64,
    /// The PC's performance counter, in units of 100 ns.
    pub pc_time: u64,
}

/// What Windows answered instead of doing what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (0x{:08X})", self.message, self.code)
    }
}
