use std::time::Duration;

use engine::capture::{Failure, Packet};

pub const SECOND: Duration = Duration::from_secs(1);

/// What was happening on an output during one second.
#[derive(Clone, Copy, PartialEq)]
enum Apps {
    None,
    Some,
    /// An app started or stopped during the second.
    Changing,
    Unknown,
    /// Not an output.
    DoesNotApply,
}

#[derive(Default)]
struct Seconds {
    seconds: u64,
    frames: u64,
    with_sound: u64,
    only_zeros: u64,
    no_data: u64,
}

/// What a recording received, second by second.
pub struct Tally {
    rate: u32,
    frames: u64,
    packets: u64,
    silent: u64,
    discontinuities: u64,
    untimed: u64,
    kinds: Vec<(Apps, Seconds)>,

    /// The second in progress.
    second_ends: Duration,
    second_frames: u64,
    second_has_sound: bool,
    apps_at_start: Apps,
    is_dry: bool,
}

impl Tally {
    pub fn new(rate: u32, now: Duration, apps: Option<&Result<usize, Failure>>) -> Self {
        Self {
            rate,
            frames: 0,
            packets: 0,
            silent: 0,
            discontinuities: 0,
            untimed: 0,
            kinds: Vec::new(),
            second_ends: now + SECOND,
            second_frames: 0,
            second_has_sound: false,
            apps_at_start: apps_of(apps),
            is_dry: false,
        }
    }

    /// Counts a packet. Returns true if it ends a time without data.
    pub fn packet(&mut self, packet: &Packet) -> bool {
        self.packets += 1;
        self.silent += u64::from(packet.silent);
        self.discontinuities += u64::from(packet.discontinuity);
        self.untimed += u64::from(packet.reading.is_none());
        self.frames += packet.samples.len() as u64;
        self.second_frames += packet.samples.len() as u64;
        self.second_has_sound |= packet.samples.iter().any(|&sample| sample != 0.0);
        std::mem::take(&mut self.is_dry)
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn second_is_over(&self, now: Duration) -> bool {
        now >= self.second_ends
    }

    /// Ends a second. Returns true if it is the first without data.
    pub fn end_second(
        &mut self,
        now: Duration,
        apps: Option<&Result<usize, Failure>>,
    ) -> bool {
        let apps = apps_of(apps);
        let kind = match (self.apps_at_start, apps) {
            (start, end) if start == end => start,
            (Apps::Unknown, _) | (_, Apps::Unknown) => Apps::Unknown,
            _ => Apps::Changing,
        };
        let index = self.kinds.iter().position(|(k, _)| *k == kind);
        let index = index.unwrap_or_else(|| {
            self.kinds.push((kind, Seconds::default()));
            self.kinds.len() - 1
        });
        let seconds = &mut self.kinds[index].1;
        seconds.seconds += 1;
        seconds.frames += self.second_frames;
        let has_data = self.second_frames > 0;
        match (has_data, self.second_has_sound) {
            (_, true) => seconds.with_sound += 1,
            (true, false) => seconds.only_zeros += 1,
            (false, false) => seconds.no_data += 1,
        }

        self.second_ends = now + SECOND;
        self.second_frames = 0;
        self.second_has_sound = false;
        self.apps_at_start = apps;
        let was_dry = std::mem::replace(&mut self.is_dry, !has_data);
        self.is_dry && !was_dry
    }

    pub fn describe(&self, lasted: &str) -> Vec<String> {
        let sound = |frames: u64| format!("{:.1} s of sound", frames as f64 / f64::from(self.rate));
        let mut lines = vec![
            format!(
                "  lasted {lasted}, with {} in {} packets",
                sound(self.frames),
                self.packets
            ),
            format!(
                "  marked silent: {} packets; after a gap: {}; without a valid time: {}",
                self.silent, self.discontinuities, self.untimed
            ),
        ];
        for (kind, name) in [
            (Apps::None, "no other app playing"),
            (Apps::Some, "another app playing"),
            (Apps::Changing, "an app starting or stopping"),
            (Apps::Unknown, "not known whether an app was playing"),
            (Apps::DoesNotApply, "in all"),
        ] {
            let Some((_, s)) = self.kinds.iter().find(|(k, _)| *k == kind) else {
                continue;
            };
            lines.push(format!(
                "  {name}: {} s, with {}; {} s with sound, {} s with only zeros, {} s with no data",
                s.seconds,
                sound(s.frames),
                s.with_sound,
                s.only_zeros,
                s.no_data
            ));
        }
        lines
    }
}

fn apps_of(apps: Option<&Result<usize, Failure>>) -> Apps {
    match apps {
        None => Apps::DoesNotApply,
        Some(Err(_)) => Apps::Unknown,
        Some(Ok(0)) => Apps::None,
        Some(Ok(_)) => Apps::Some,
    }
}
