use std::fmt::Write;

use engine::capture::{Device, DeviceId, DeviceState, Direction, Failure, Role};

use crate::Audio;

/// Numbers devices, so that the report need not show Windows' identifiers.
#[derive(Default)]
pub struct Devices {
    known: Vec<Device>,
}

impl Devices {
    /// Reads the devices again, keeping the numbers of those already known. Returns how many
    /// there were before.
    pub fn update(&mut self, audio: &mut impl Audio) -> Result<usize, Failure> {
        let before = self.known.len();
        for device in audio.devices()? {
            match self.known.iter_mut().find(|known| known.id == device.id) {
                Some(known) => *known = device,
                None => self.known.push(device),
            }
        }
        Ok(before)
    }

    pub fn knows(&self, id: &DeviceId) -> bool {
        self.known.iter().any(|device| device.id == *id)
    }

    /// What the report calls a device.
    pub fn label(&self, id: &DeviceId) -> String {
        match self.known.iter().position(|device| device.id == *id) {
            Some(index) => format!("device {}", index + 1),
            None => "an unknown device".into(),
        }
    }

    /// Describes the devices known after the first `skip`, with what each is the default for.
    pub fn describe(&self, skip: usize, audio: &mut impl Audio) -> Vec<String> {
        let mut lines = Vec::new();
        for (index, device) in self.known.iter().enumerate().skip(skip) {
            let mut line = format!(
                "device {}: {}, {}, {}",
                index + 1,
                device.name,
                direction_name(device.direction),
                state_name(device.state)
            );
            for role in [Role::Default, Role::Communications] {
                let default = audio.default_device(device.direction, role);
                if default.is_ok_and(|id| id.as_ref() == Some(&device.id)) {
                    let _ = write!(line, ", {}", default_name(device.direction, role));
                }
            }
            lines.push(line);
        }
        lines
    }
}

pub fn default_name(direction: Direction, role: Role) -> &'static str {
    match (direction, role) {
        (Direction::Input, Role::Default) => "default input",
        (Direction::Input, Role::Communications) => "communications input",
        (Direction::Output, Role::Default) => "default output",
        (Direction::Output, Role::Communications) => "communications output",
    }
}

pub fn state_name(state: DeviceState) -> &'static str {
    match state {
        DeviceState::Active => "active",
        DeviceState::Disabled => "disabled",
        DeviceState::NotPresent => "not present",
        DeviceState::Unplugged => "unplugged",
    }
}

fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Input => "input",
        Direction::Output => "output",
    }
}
