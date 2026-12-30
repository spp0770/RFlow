//! RFlow's platform-independent control loop. Times are seconds, duties are percentages.
use serde::{Deserialize, Serialize};

// Preserve the v0.1 profile file layout. A slot never identifies a physical device.
pub const CHANNELS: [&str; 4] = ["Profile 1", "Profile 2", "Profile 3", "Profile 4"];
pub const PRESETS: [&str; 3] = ["Quiet", "Balanced", "Cool"];
pub const MIN_DUTY: u8 = 40;
pub const NVIDIA_MIN_DUTY: u8 = 30;
pub const FALLBACK: u8 = 83;
pub const MAX_TEMP: u8 = 100;
pub const MAX_TRIP: u8 = 98;

// Use only documented model IDs. A suffix (especially a mobile one) can
// change the thermal specification. See the references in README.md.
pub fn ryzen_max(brand: &str) -> Option<u8> {
    let mut words = brand.split_whitespace();
    if words.next()? != "AMD" || words.next()? != "Ryzen" {
        return None;
    }
    match (words.next()?, words.next()?) {
        ("7", "7800X3D") | ("9", "7900X3D" | "7950X3D") => Some(89),
        ("7", "5800X3D") => Some(90),
        ("7", "9800X3D" | "7700X") | ("9", "9950X3D" | "9900X3D" | "7950X") | ("5", "7600X") => {
            Some(95)
        }
        _ => None,
    }
}

pub fn cpu_trip(max: Option<u8>) -> u8 {
    max.filter(|n| (89..=115).contains(n))
        .map_or(FALLBACK, |n| (n - 2).min(MAX_TRIP))
}

// The CPU input may already include a hotter GPU. A GPU always keeps
// its own lower ceiling, including when it is cooler than the CPU.
pub fn margin(raw: u32, trip: u8, gpu: u32) -> i32 {
    (i32::from(trip) * 1000 - raw as i32).min(i32::from(FALLBACK) * 1000 - gpu as i32)
}

pub fn emergency(was_hot: bool, headroom: i32) -> bool {
    headroom <= 0 || was_hot && headroom <= 4000
}
pub const LIMITS: [(u8, u8); 4] = [(1, 12), (0, 20), (2, 20), (1, 10)];

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    /// Each point is [degrees Celsius, duty percent].
    pub points: [[u8; 2]; 6],
    /// Filter time, release hold time, rise and fall limits in percentage points/s.
    pub response: [u8; 4],
}

impl Curve {
    pub fn preset(i: usize) -> Self {
        let (duties, response) = match i {
            0 => ([40, 40, 42, 49, 75, 100], [7, 8, 5, 2]),
            1 => ([40, 42, 47, 57, 78, 100], [4, 5, 8, 3]),
            _ => ([45, 50, 58, 68, 87, 100], [2, 3, 14, 5]),
        };
        let xs = [30, 50, 62, 71, 78, 87];
        Self {
            points: std::array::from_fn(|j| [xs[j], duties[j]]),
            response,
        }
    }

    pub fn valid(&self) -> bool {
        self.points[0][0] == 30
            && self.points[0][1] >= NVIDIA_MIN_DUTY
            && self.points[5][0] <= MAX_TEMP
            && self.points[5][1] <= 100
            && self
                .points
                .windows(2)
                .all(|p| p[0][0].saturating_add(2) <= p[1][0] && p[0][1] <= p[1][1])
            && self
                .response
                .iter()
                .zip(LIMITS)
                .all(|(v, (lo, hi))| (lo..=hi).contains(v))
    }

    pub fn edit(&mut self, i: usize, x: u8, y: u8) {
        if i >= self.points.len() {
            return;
        }
        let lo = if i == 0 {
            NVIDIA_MIN_DUTY
        } else {
            self.points[i - 1][1]
        };
        let [max_x, max_y] = self
            .points
            .get(i + 1)
            .map_or([MAX_TEMP, 100], |p| [p[0] - 2, p[1]]);
        if i > 0 {
            self.points[i][0] = x.clamp(self.points[i - 1][0] + 2, max_x);
        }
        self.points[i][1] = y.clamp(lo, max_y);
    }

    pub fn duty_at(&self, temp: f32) -> f32 {
        for p in self.points.windows(2) {
            let [x, y] = p[0].map(f32::from);
            let [x2, y2] = p[1].map(f32::from);
            if temp <= x2 {
                return y + (y2 - y) * ((temp - x) / (x2 - x)).max(0.0);
            }
        }
        self.points[5][1] as f32
    }
    pub fn bounded(mut self, minimum: u8) -> Self {
        for point in &mut self.points {
            point[1] = point[1].max(minimum);
        }
        self
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    pub curves: [Curve; 4],
    pub selected: usize,
}

impl Profiles {
    pub fn valid(&self) -> bool {
        self.selected < CHANNELS.len() && self.curves.iter().all(Curve::valid)
    }
}

impl Default for Profiles {
    fn default() -> Self {
        Self {
            curves: [Curve::preset(0); 4],
            selected: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub raw: f32,
    pub filtered: f32,
    pub duty: f32,
    pub guard: bool,
}

#[derive(Default, Clone)]
pub struct Controller {
    pub reading: Reading,
    history: Option<[f32; 2]>,
    hold: f32,
    emergency: bool,
}

impl Controller {
    /// Begin a control handoff at full speed.
    pub fn takeover() -> Self {
        Self {
            reading: Reading {
                duty: 100.,
                ..Reading::default()
            },
            ..Self::default()
        }
    }

    /// The caller must release the header on any error. No allocation or I/O here.
    pub fn tick(&mut self, curve: &Curve, raw: f32, dt: f32) -> Result<Reading, &'static str> {
        self.tick_with_margin(
            curve,
            raw,
            dt,
            ((FALLBACK as f32 - raw) * 1000.).round() as i32,
        )
    }

    /// The hottest sample sets the curve. The smallest remaining thermal
    /// margin of any sensor in this group sets the emergency override.
    pub fn tick_with_margin(
        &mut self,
        curve: &Curve,
        raw: f32,
        dt: f32,
        headroom: i32,
    ) -> Result<Reading, &'static str> {
        if !(10.0..=115.0).contains(&raw) {
            return Err("Invalid CPU temperature");
        }
        if !(0.01..=2.0).contains(&dt) {
            return Err("Stale sensor sample");
        }
        if !curve.valid() {
            return Err("Invalid curve");
        }
        let [tau, delay, up, down] = curve.response.map(f32::from);
        let last = self.reading;
        let filtered = if let Some([a, b]) = self.history {
            // Reject one-sample excursions before applying a time-aware low-pass filter.
            let median = raw.clamp(a.min(b), a.max(b));
            last.filtered + (median - last.filtered) * (1.0 - (-dt / tau).exp())
        } else {
            raw
        };
        self.history = Some([self.history.map_or(raw, |h| h[1]), raw]);
        let target = curve.duty_at(filtered);
        let mut duty = last.duty;
        self.hold = (self.hold - dt).clamp(0., delay);
        if duty == 0. {
            duty = target;
        } else if target > duty {
            duty = target.min(duty + dt * up);
            self.hold = delay;
        } else if self.hold <= 0. && target < duty - 1. {
            duty = target.max(duty - dt * down);
        }

        self.emergency = emergency(self.emergency, headroom);
        let guard = self.emergency;
        if guard {
            duty = 100.;
            self.hold = delay;
        }
        self.reading = Reading {
            raw,
            filtered,
            duty,
            guard,
        };
        Ok(self.reading)
    }
}

#[cfg(test)]
mod test_trace;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_cannot_break_the_curve() {
        let mut c = Curve::preset(0);
        for i in 0..6 {
            for x in 0..=255 {
                c.edit(i, x, 255 - x);
                assert!(c.valid());
            }
        }
        assert_eq!(c.points[5][0], MAX_TEMP);
        let mut c = Curve::preset(0);
        c.edit(5, 87, 85);
        assert!(c.valid());
        assert_eq!(c.duty_at(91.), 85.);
        c.points[5][1] = 101;
        assert!(!c.valid());
    }
    #[test]
    fn rejects_bad_profiles() {
        let mut p = Profiles::default();
        p.curves[2].points[2][0] = 50;
        assert!(!p.valid());
        p.curves[2] = Curve::preset(0);
        p.curves[3].response[0] = 0;
        assert!(!p.valid());
        assert!(serde_json::from_str::<Profiles>(r#"{"selected":9}"#).is_err());
    }
    #[test]
    fn linear_interpolation_and_clamping() {
        let c = Curve::preset(0);
        assert_eq!(c.duty_at(15.), 40.);
        assert_eq!(c.duty_at(56.), 41.);
        assert_eq!(c.duty_at(100.), 100.);
    }
    #[test]
    fn suppresses_spike_then_tracks_sustained_load() {
        let c = Curve::preset(0);
        let mut s = Controller::default();
        let base = s.tick(&c, 55., 0.5).unwrap().duty;
        for t in [77., 77., 55., 55., 55.] {
            assert!(s.tick(&c, t, 0.5).unwrap().duty - base < 1.);
        }
        for _ in 0..100 {
            s.tick(&c, 75., 0.5).unwrap();
        }
        assert!((s.reading.duty - c.duty_at(75.)).abs() < 0.2);
    }
    #[test]
    fn unfiltered_guard_and_latched_release() {
        let c = Curve::preset(0);
        let mut s = Controller::default();
        for (t, d) in [(50., 40.), (78., 40.), (83., 100.), (79., 100.)] {
            assert_eq!(s.tick(&c, t, 0.5).unwrap().duty, d);
        }
        for _ in 0..15 {
            assert_eq!(s.tick(&c, 55., 0.5).unwrap().duty, 100.);
        }
        assert_eq!(s.tick(&c, 55., 0.5).unwrap().duty, 99.);
    }
    #[test]
    fn model_and_spike_response() {
        let trip = cpu_trip(ryzen_max("AMD Ryzen 7 7800X3D 8-Core Processor"));
        assert_eq!(trip, 87);
        assert_eq!(cpu_trip(ryzen_max("AMD Ryzen 7 7800X3DX")), 83);
        assert_eq!(cpu_trip(ryzen_max("AMD Ryzen 7 9800X3D")), 93);
        assert_eq!(cpu_trip(Some(100)), 98);
        assert_eq!(cpu_trip(Some(255)), 83);
        for steps in [14, 20] {
            let mut s = Controller::default();
            let mut c = Curve::preset(0);
            c.points[5] = [83, 100]; // v0.10.4 saved Quiet
            s.tick(&c, 55., 0.75).unwrap();
            for _ in 0..steps {
                let r = s
                    .tick_with_margin(&c, 83., 0.75, margin(83000, trip, 0))
                    .unwrap();
                assert!(!r.guard && r.duty < 100.);
            }
            println!(
                "{}s @ 83 C: {:.1}% duty",
                steps as f32 * 0.75,
                s.reading.duty
            );
            assert!(
                s.tick_with_margin(&c, 87., 0.75, margin(87000, trip, 0))
                    .unwrap()
                    .guard
            );
            assert_eq!(s.reading.duty, 100.);
            assert!(s.tick_with_margin(&c, 83., 0.75, 4000).unwrap().guard);
            assert!(!s.tick_with_margin(&c, 82., 0.75, 5000).unwrap().guard);
        }
    }
    #[test]
    fn invalid_or_stale_sample_fails_closed() {
        let mut s = Controller::takeover();
        let c = Curve::preset(0);
        for (raw, dt) in [
            (f32::NAN, 0.5),
            (70., 2.1),
            (0., 1.),
            (50., f32::NAN),
            (120., 0.5),
        ] {
            assert!(s.tick(&c, raw, dt).is_err());
        }
        assert_eq!(s.tick(&c, 50., 0.5).unwrap().duty, 99.);
    }
    #[test]
    fn limits_both_ramps_until_guard() {
        for preset in 0..3 {
            let c = Curve::preset(preset);
            let mut s = Controller::default();
            let mut prev = s.tick(&c, 55., 0.5).unwrap().duty;
            for step in 0..240 {
                let v = s
                    .tick(&c, test_trace::temperature(step as f32 / 2.), 0.5)
                    .unwrap()
                    .duty;
                assert!((40.0..=100.0).contains(&v));
                assert!(
                    v - prev <= c.response[2] as f32 / 2. + 0.001
                        && prev - v <= c.response[3] as f32 / 2. + 0.001
                );
                prev = v;
            }
        }
    }
}
