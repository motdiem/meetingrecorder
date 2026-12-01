use engine::capture::ClockReading;

/// An interval is steady if both clocks agree within this share of it: 50 ms in 10 s. Much less
/// would leave out some intervals of a clock whose readings jitter, and bias the rest. A shorter
/// stop therefore counts as steady, and shows only in the most that was lost.
const STEADY: f64 = 0.005;

/// Compares a device's clock with the PC's.
#[derive(Default)]
pub struct Drift {
    first: Option<ClockReading>,
    last: Option<ClockReading>,
    intervals: u32,
    steady_intervals: u32,
    /// Seconds by each clock, over the steady intervals.
    steady_device: f64,
    steady_pc: f64,
    /// The most seconds that the device's clock lost against the PC's in one interval.
    most_lost: f64,
}

impl Drift {
    pub fn add(&mut self, reading: ClockReading) {
        self.first.get_or_insert(reading);
        if let Some(last) = self.last {
            let (device, pc) = seconds_between(&last, &reading);
            if pc > 0.0 {
                self.intervals += 1;
                self.most_lost = self.most_lost.max(pc - device);
                if (device / pc - 1.0).abs() < STEADY {
                    self.steady_intervals += 1;
                    self.steady_device += device;
                    self.steady_pc += pc;
                }
            }
        }
        self.last = Some(reading);
    }

    pub fn describe(&self) -> String {
        let (Some(first), Some(last)) = (&self.first, &self.last) else {
            return "too few to tell".into();
        };
        let (device, pc) = seconds_between(first, last);
        if pc <= 0.0 {
            return "too few to tell".into();
        }
        let in_all = ppm(device, pc);
        let lost = self.most_lost * 1000.0;
        if self.steady_intervals == 0 {
            return format!(
                "{in_all:.1} ppm in all, never steady; {lost:.1} ms lost at most in one"
            );
        }
        let steady = ppm(self.steady_device, self.steady_pc);
        format!(
            "{in_all:.1} ppm in all, {steady:.1} ppm while steady ({} of {} intervals), or {:.0} ms in 2 hours; {lost:.1} ms lost at most in one",
            self.steady_intervals,
            self.intervals,
            steady * 7.2
        )
    }
}

/// Seconds by the device's clock and by the PC's.
fn seconds_between(from: &ClockReading, to: &ClockReading) -> (f64, f64) {
    let position = to.position as f64 - from.position as f64;
    let pc = to.pc_time as f64 - from.pc_time as f64;
    (position / to.frequency as f64, pc / 1e7)
}

fn ppm(device: f64, pc: f64) -> f64 {
    (device / pc - 1.0) * 1e6
}
