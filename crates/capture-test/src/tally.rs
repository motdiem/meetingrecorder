use std::time::Duration;

use engine::capture::{Failure, Packet};

const SECOND: Duration = Duration::from_secs(1);
/// A longer time without looking leaves what happened meanwhile unknown.
pub const LONG_PAUSE: Duration = Duration::from_millis(500);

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

impl From<&Result<usize, Failure>> for Apps {
    fn from(apps: &Result<usize, Failure>) -> Self {
        match apps {
            Ok(0) => Self::None,
            Ok(_) => Self::Some,
            Err(_) => Self::Unknown,
        }
    }
}

/// What is known of the apps during a time, from best to worst.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    NoChange,
    Change,
    /// Not all of it.
    Unknown,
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
    seen: Seen,
    /// What was seen in the one before.
    seen_before: Seen,

    last_apps: Apps,
    looked: Duration,
    is_dry: bool,
}

impl Tally {
    /// `apps` is how many other apps are playing, or `None` for an input, where it does not
    /// matter.
    pub fn new(rate: u32, now: Duration, apps: Option<&Result<usize, Failure>>) -> Self {
        let apps = apps.map_or(Apps::DoesNotApply, Apps::from);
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
            seen: Seen::NoChange,
            seen_before: Seen::NoChange,
            last_apps: apps,
            looked: now,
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

    /// How many packets Windows has marked as coming after a break.
    pub fn breaks(&self) -> u64 {
        self.discontinuities
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn second_is_over(&self, now: Duration) -> bool {
        now >= self.second_ends
    }

    /// Notes how many other apps are playing now. After a long time without looking, what played
    /// meanwhile is not known.
    pub fn apps(&mut self, now: Duration, apps: &Result<usize, Failure>) {
        let before = std::mem::replace(&mut self.last_apps, apps.into());
        let looked_away = now - std::mem::replace(&mut self.looked, now) >= LONG_PAUSE;
        let seen = match (before, self.last_apps) {
            (Apps::Unknown, _) | (_, Apps::Unknown) => Seen::Unknown,
            _ if looked_away => Seen::Unknown,
            (before, now) if before != now => Seen::Change,
            _ => Seen::NoChange,
        };
        self.seen = self.seen.max(seen);
    }

    /// Ends a second. Returns true if it is the first without data.
    pub fn end_second(&mut self, now: Duration) -> bool {
        // Sound can arrive a little after its app has stopped, so what was seen in the second
        // before counts too.
        let kind = match self.seen.max(self.seen_before) {
            Seen::NoChange => self.last_apps,
            Seen::Change => Apps::Changing,
            Seen::Unknown => Apps::Unknown,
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
        self.seen_before = std::mem::replace(&mut self.seen, Seen::NoChange);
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
                "  marked silent: {} packets; after a break: {}; without a valid time: {}",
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
