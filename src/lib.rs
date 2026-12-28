//! RFlow's platform-independent control loop. Times are seconds, duties are percentages.
use serde::{Deserialize, Serialize};

// Preserve the v0.1 profile file layout. A slot never identifies a physical device.
pub const CHANNELS: [&str; 4] = ["Profile 1", "Profile 2", "Profile 3", "Profile 4"];
pub const PRESETS: [&str; 3] = ["Quiet", "Balanced", "Cool"];
pub const MIN_DUTY: u8 = 40;
pub const FULL: u8 = 83;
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
        let xs = [30, 50, 62, 71, 78, FULL];
        Self {
            points: std::array::from_fn(|j| [xs[j], duties[j]]),
            response,
        }
    }

    pub fn valid(&self) -> bool {
        self.points[0][0] == 30
            && self.points[0][1] >= MIN_DUTY
            && self.points[5] == [FULL, 100]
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
        if i >= 5 {
            return;
        }
        let lo = if i == 0 {
            MIN_DUTY
        } else {
            self.points[i - 1][1]
        };
        if i > 0 {
            self.points[i][0] = x.clamp(self.points[i - 1][0] + 2, self.points[i + 1][0] - 2);
        }
        self.points[i][1] = y.clamp(lo, self.points[i + 1][1]);
    }

    pub fn duty_at(&self, temp: f32) -> f32 {
        for p in self.points.windows(2) {
            let [x, y] = p[0].map(f32::from);
            let [x2, y2] = p[1].map(f32::from);
            if temp <= x2 {
                return y + (y2 - y) * ((temp - x) / (x2 - x)).max(0.0);
            }
        }
        100.0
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

#[derive(Default)]
pub struct Controller {
    pub reading: Reading,
    history: Option<[f32; 2]>,
    hold: f32,
    emergency: bool,
}

impl Controller {
    /// Start an actual handoff at full speed. Simulations can instead use Default.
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
        self.hold = (self.hold - dt).max(0.);
        if duty == 0. {
            duty = target;
        } else if target > duty {
            duty = target.min(duty + dt * up);
            self.hold = delay;
        } else if self.hold <= 0. && target < duty - 1. {
            duty = target.max(duty - dt * down);
        }

        // Raw heat always takes precedence over all acoustic settings.
        self.emergency = raw >= FULL as f32 || (self.emergency && raw >= 76.);
        let floor = if self.emergency {
            100.
        } else if raw >= 80. {
            90.
        } else if raw >= 78. {
            75.
        } else {
            MIN_DUTY as f32
        };
        let guard = floor > duty || self.emergency;
        if guard {
            self.hold = delay;
        }
        self.reading = Reading {
            raw,
            filtered,
            duty: duty.max(floor).min(100.),
            guard,
        };
        Ok(self.reading)
    }
}

/// A repeatable temperature trace for the editor and regression tests.
pub fn demo(t: f32) -> f32 {
    let wave = t.rem_euclid(60.);
    let pulse = |center: f32, width: f32| (1. - (wave - center).abs() / width).max(0.);
    55.0 + 1.5 * (t * 0.68).sin()
        + 0.7 * (t * 2.7).sin()
        + 19. * pulse(8., 1.4)
        + 15. * pulse(18., 1.)
        + 20. * pulse(22., 1.7)
        + 16. * (pulse(40., 12.) * 1.7).min(1.)
        + 17. * pulse(55., 1.5)
}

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
        assert_eq!(c.points[5], [83, 100]);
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
        for (t, d) in [(50., 40.), (78., 75.), (80., 90.), (83., 100.), (77., 100.)] {
            assert_eq!(s.tick(&c, t, 0.5).unwrap().duty, d);
        }
        for _ in 0..15 {
            assert_eq!(s.tick(&c, 55., 0.5).unwrap().duty, 100.);
        }
        assert_eq!(s.tick(&c, 55., 0.5).unwrap().duty, 99.);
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
                let v = s.tick(&c, demo(step as f32 / 2.), 0.5).unwrap().duty;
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
