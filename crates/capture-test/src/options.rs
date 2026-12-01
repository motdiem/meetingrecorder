use std::time::Duration;

use engine::capture::{Role, StreamSettings};

#[derive(Clone, Debug)]
pub struct Options {
    pub length: Duration,
    pub microphone: bool,
    pub outputs: bool,
    /// Which default microphone to record.
    pub microphone_role: Role,
    /// Move to the new device when a default device changes or is lost.
    pub follow: bool,
    pub settings: StreamSettings,
}

impl Options {
    pub fn new(length: Duration) -> Self {
        Self {
            length,
            microphone: true,
            outputs: true,
            microphone_role: Role::Default,
            follow: false,
            settings: StreamSettings::default(),
        }
    }
}
