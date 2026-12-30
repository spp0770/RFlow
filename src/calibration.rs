//! Automatic low-speed checks. Only the hardware worker chooses probe duties.
//! A quiet, spinning fan is sampled on the regular heartbeat. No stall hunting.
use super::{Channel, GpuStatus, Result};
use std::time::{Duration, Instant};

const STEPS: [u8; 7] = [50, 40, 37, 34, 31, 28, LOWEST_TEST];
const MARGIN: u8 = 5;
pub const LOWEST_TEST: u8 = 25;
const SETTLE: Duration = Duration::from_secs(3);
const SAMPLE_GAP: Duration = Duration::from_millis(650);
const SAMPLES: u8 = 4;
const MAX_STEP: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Cpu,
    Case,
}
impl Role {
    fn minimum_rpm(self) -> u32 {
        match self {
            Self::Cpu => 500,
            Self::Case => 350,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub tested: u8,
    pub rpm: u32,
    pub reference: u32,
}
impl Limit {
    pub fn usable(self, role: Role, rpm: u32) -> bool {
        rpm >= role.minimum_rpm() && rpm * 100 >= self.rpm * 85
    }
    pub fn minimum(self) -> u8 {
        self.tested.saturating_add(MARGIN)
    }
    pub fn valid(self, role: Role) -> bool {
        STEPS.contains(&self.tested)
            && self.minimum() < rflow::MIN_DUTY
            && (role.minimum_rpm()..super::FAST_TACH).contains(&self.rpm)
            && (self.rpm..super::FAST_TACH).contains(&self.reference)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Stage {
    #[default]
    Idle,
    Waiting,
    Testing,
    Done,
    Unchanged,
    Interrupted,
    Revoked,
}
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Feedback {
    pub stage: Stage,
    pub limit: Option<Limit>,
}
impl Feedback {
    // Only the active probe deliberately runs below the old limit. Fans
    // waiting their turn or interrupted by load are still on normal control.
    // Latch a failure so a faster reading at the fallback duty cannot revive it.
    pub(super) fn checked_minimum(
        &mut self,
        role: Role,
        rpm: u32,
        recheck: &mut Option<Recheck>,
        now: Instant,
    ) -> Option<u8> {
        let limit = self.limit?;
        if let Some(check) = recheck {
            if !check.expired(now) {
                return None;
            }
        } else if limit.usable(role, rpm) {
            return Some(limit.minimum());
        }
        if self.stage != Stage::Testing {
            self.limit = None;
            self.stage = Stage::Revoked;
            *recheck = None;
        }
        None
    }

    pub fn suffix(self, out: &mut String) {
        use std::fmt::Write;
        if self == Self::default() {
            return;
        }
        let (tested, rpm, reference) = self
            .limit
            .map_or((0, 0, 0), |l| (l.tested, l.rpm, l.reference));
        let _ = write!(out, " CAL:{:?}:{tested}:{rpm}:{reference}", self.stage);
    }
    pub fn parse(line: &str, role: Option<Role>) -> Result<(&str, Self)> {
        let Some((line, data)) = line.rsplit_once(" CAL:") else {
            return Ok((line, Self::default()));
        };
        let role = role.ok_or("Unexpected fan calibration")?;
        let mut fields = data.split(':');
        let stage = match fields.next() {
            Some("Idle") => Stage::Idle,
            Some("Waiting") => Stage::Waiting,
            Some("Testing") => Stage::Testing,
            Some("Done") => Stage::Done,
            Some("Unchanged") => Stage::Unchanged,
            Some("Interrupted") => Stage::Interrupted,
            Some("Revoked") => Stage::Revoked,
            _ => return Err("Invalid calibration state".into()),
        };
        let l = Limit {
            tested: fields
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("Missing test duty")?,
            rpm: fields
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("Missing test speed")?,
            reference: fields
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or("Missing reference speed")?,
        };
        let limit = (l.tested != 0 || l.rpm != 0 || l.reference != 0).then_some(l);
        if fields.next().is_some()
            || limit.is_some_and(|l| !l.valid(role))
            || stage == Stage::Done && limit.is_none()
            || stage == Stage::Revoked && limit.is_some()
        {
            return Err("Invalid calibration result".into());
        }
        Ok((line, Self { stage, limit }))
    }
}

struct Probe {
    step: usize,
    since: Instant,
    last: Instant,
    readings: u8,
    low: u32,
    high: u32,
    previous: u32,
    reference: u32,
    best: Option<Limit>,
}
impl Probe {
    fn start(now: Instant) -> Self {
        Self {
            step: 0,
            since: now,
            last: now,
            readings: 0,
            low: u32::MAX,
            high: 0,
            previous: 0,
            reference: 0,
            best: None,
        }
    }
    // Return a duty only while actively testing. Use elapsed time as well
    // as sample count so a burst of requests cannot fabricate stability.
    fn tick(&mut self, now: Instant, role: Role, rpm: u32) -> Option<u8> {
        let duty = STEPS[self.step];
        if rpm < role.minimum_rpm() || now.duration_since(self.since) > MAX_STEP {
            return None;
        }
        if now.duration_since(self.since) < SETTLE || now.duration_since(self.last) < SAMPLE_GAP {
            return Some(duty);
        }
        self.last = now;
        self.low = self.low.min(rpm);
        self.high = self.high.max(rpm);
        self.readings += 1;
        if self.readings < SAMPLES {
            return Some(duty);
        }
        // A tach that does not respond to the first change could belong
        // to another header. Reject abrupt drops and noisy plateaus.
        if self.high - self.low > self.low / 10
            || self.step == 1 && self.high * 100 > self.previous * 94
            || self.step > 0
                && (self.low * 100 < self.previous * 65 || self.high * 100 > self.previous * 105)
        {
            return None;
        }
        if duty == 40 {
            self.reference = self.low;
        }
        let limit = Limit {
            tested: duty,
            rpm: self.low,
            reference: self.reference,
        };
        if limit.valid(role) {
            self.best = Some(limit);
        }
        let next = *STEPS.get(self.step + 1)?;
        // Stop above the RPM guard if the next step is likely to cross it.
        if self.low * u32::from(next) < (role.minimum_rpm() + 25) * u32::from(duty) {
            return None;
        }
        self.previous = self.low;
        self.since = now;
        self.step += 1;
        self.readings = 0;
        self.low = u32::MAX;
        self.high = 0;
        Some(next)
    }
}

#[derive(Default)]
pub(super) struct Run {
    mask: u8,
    probe: Option<Probe>,
}

impl Run {
    pub(super) fn starting(&self, mask: u8) -> bool {
        mask != 0 && self.mask == 0
    }
    pub(super) fn update(
        &mut self,
        channels: &mut [Channel],
        mask: u8,
        status: GpuStatus,
        now: Instant,
    ) -> Result<Option<(usize, u32)>> {
        if mask == 0 {
            if self.mask != 0 {
                for c in channels {
                    if c.cal.stage != Stage::Revoked {
                        c.cal.stage = Stage::Idle;
                    }
                }
                *self = Self::default();
            }
            return Ok(None);
        }
        if self.mask == 0 {
            if (mask as usize) >> channels.len() != 0 {
                return Err("Invalid calibration selection".into());
            }
            for (i, c) in channels.iter_mut().enumerate() {
                if mask & (1 << i) != 0 {
                    if !c.started || c.role.is_none() || c.nvidia.is_some() {
                        return Err("Calibration requires an active motherboard fan.".into());
                    }
                    c.cal.stage = Stage::Waiting;
                }
            }
            self.mask = mask;
        } else if self.mask != mask {
            return Err("Calibration selection changed".into());
        }
        let unsafe_load = status != GpuStatus::Ready
            || channels
                .iter()
                .any(|c| c.hot || c.temperature >= 68000 || c.driver_auto || c.duty > 60);
        if unsafe_load {
            for c in channels {
                if matches!(c.cal.stage, Stage::Testing | Stage::Waiting) {
                    c.cal.stage = Stage::Interrupted;
                }
            }
            self.probe = None;
            return Ok(None);
        }
        let Some((i, c)) = channels
            .iter_mut()
            .enumerate()
            .find(|(_, c)| matches!(c.cal.stage, Stage::Testing | Stage::Waiting))
        else {
            return Ok(None);
        };
        let role = c.role.ok_or("Unknown header")?;
        let probe = self.probe.get_or_insert_with(|| Probe::start(now));
        if let Some(percent) = probe.tick(now, role, c.rpm) {
            c.cal.stage = Stage::Testing;
            return Ok(Some((i, u32::from(percent))));
        }
        c.cal.limit = probe.best;
        c.recheck = None;
        c.cal.stage = if probe.best.is_some() {
            Stage::Done
        } else {
            Stage::Unchanged
        };
        self.probe = None;
        Ok(None)
    }
}

// A protected plan identifies the board and header but cannot tell us
// whether the user has replaced the physical fan. Recheck it under normal
// control at 40–42% before accepting the stored low-speed measurement.
#[derive(Default)]
pub(super) struct Recheck {
    since: Option<Instant>,
    last: Option<Instant>,
    samples: u8,
}
impl Recheck {
    fn expired(&self, now: Instant) -> bool {
        self.since.is_some_and(|t| now.duration_since(t) > MAX_STEP)
    }
    pub(super) fn ready(&mut self, now: Instant, duty: u32, rpm: u32, reference: u32) -> bool {
        if !(40..=42).contains(&duty) {
            *self = Self::default();
            return false;
        }
        if now.duration_since(*self.since.get_or_insert(now)) < SETTLE {
            return false;
        }
        if rpm.abs_diff(reference) * 5 > reference {
            self.samples = 0;
        } else if self
            .last
            .is_none_or(|t| now.duration_since(t) >= SAMPLE_GAP)
        {
            self.last = Some(now);
            self.samples += 1;
        }
        self.samples >= SAMPLES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn simulate(role: Role, mut rpm: impl FnMut(u8) -> u32) -> Option<Limit> {
        let mut now = Instant::now();
        let mut probe = Probe::start(now);
        let mut duty = 50;
        for _ in 0..100 {
            let Some(d) = probe.tick(now, role, rpm(duty)) else {
                return probe.best;
            };
            duty = d;
            now += Duration::from_millis(750);
        }
        panic!("probe exceeded expected duration")
    }
    #[test]
    fn different_tachs_have_independent_limits_and_margin() {
        let cpu = simulate(Role::Cpu, |d| 21 * u32::from(d)).unwrap();
        assert_eq!(
            (cpu.reference, cpu.tested, cpu.rpm, cpu.minimum()),
            (840, 25, 525, 30)
        );
        let slow = simulate(Role::Case, |d| 14 * u32::from(d)).unwrap();
        assert_eq!((slow.tested, slow.rpm, slow.minimum()), (28, 392, 33));
        assert!(!slow.valid(Role::Cpu));
        assert!(!cpu.usable(Role::Cpu, 490));
        assert!(cpu.usable(Role::Cpu, 600));
        for role in [Role::Cpu, Role::Case] {
            assert!(simulate(role, |_| 900).is_none());
            assert!(simulate(role, |d| if d == 50 { 1200 } else { 550 }).is_none());
            assert!(simulate(role, |_| 230).is_none());
            let mut toggle = false;
            assert!(
                simulate(role, |_| {
                    toggle = !toggle;
                    if toggle { 800 } else { 1020 }
                })
                .is_none()
            );
        }
    }
    #[test]
    fn early_stop_uses_only_a_completed_plateau_and_never_credits_a_spammed_tach() {
        let l = simulate(Role::Case, |d| if d < 31 { 220 } else { 18 * u32::from(d) }).unwrap();
        assert_eq!(l.minimum(), 36);
        let now = Instant::now();
        let mut p = Probe::start(now);
        for _ in 0..999 {
            assert_eq!(p.tick(now, Role::Cpu, 900), Some(50));
        }
        assert_eq!(
            p.tick(now + MAX_STEP + Duration::from_secs(1), Role::Cpu, 900),
            None
        );
        assert_eq!(p.best, None);
    }
    #[test]
    fn saved_measurement_needs_a_matching_live_reference() {
        let mut check = Recheck::default();
        let mut now = Instant::now();
        for _ in 0..20 {
            now += Duration::from_secs(1);
            assert!(!check.ready(now, 42, 1100, 800));
        }
        for i in 1..=4 {
            now += Duration::from_secs(1);
            assert_eq!(check.ready(now, 42, 850, 800), i == 4);
        }
    }
    #[test]
    fn retest_latches_lost_stability_except_during_the_probe() {
        let now = Instant::now();
        let limit = Limit {
            tested: 25,
            rpm: 700,
            reference: 950,
        };
        for stage in [Stage::Idle, Stage::Done, Stage::Waiting, Stage::Interrupted] {
            let mut cal = Feedback {
                stage,
                limit: Some(limit),
            };
            let mut check = None;
            assert_eq!(
                cal.checked_minimum(Role::Cpu, 700, &mut check, now),
                Some(30)
            );
            assert_eq!(cal.checked_minimum(Role::Cpu, 550, &mut check, now), None);
            assert_eq!(cal.stage, Stage::Revoked);
            assert_eq!(cal.checked_minimum(Role::Cpu, 950, &mut check, now), None);
        }
        let mut cal = Feedback {
            stage: Stage::Testing,
            limit: Some(limit),
        };
        assert_eq!(cal.checked_minimum(Role::Cpu, 550, &mut None, now), None);
        assert_eq!(cal.stage, Stage::Testing);
        assert_eq!(cal.limit, Some(limit));
    }
    #[test]
    fn waiting_fan_cannot_keep_an_expired_reference_check() {
        let now = Instant::now();
        let mut cal = Feedback {
            stage: Stage::Waiting,
            limit: Some(Limit {
                tested: 25,
                rpm: 510,
                reference: 820,
            }),
        };
        let mut check = Some(Recheck::default());
        assert!(!check.as_mut().unwrap().ready(now, 40, 650, 820));
        assert_eq!(cal.checked_minimum(Role::Cpu, 650, &mut check, now), None);
        assert_eq!(cal.stage, Stage::Waiting);
        let late = now + MAX_STEP + Duration::from_secs(1);
        assert_eq!(cal.checked_minimum(Role::Cpu, 650, &mut check, late), None);
        assert_eq!(cal.stage, Stage::Revoked);
        assert!(cal.limit.is_none() && check.is_none());
    }
    #[test]
    fn only_a_named_fan_accepts_a_valid_report() {
        let report = Feedback {
            stage: Stage::Done,
            limit: Some(Limit {
                tested: 25,
                rpm: 510,
                reference: 820,
            }),
        };
        let mut line = "S 55 850 42".to_owned();
        report.suffix(&mut line);
        assert_eq!(Feedback::parse(&line, Some(Role::Cpu)).unwrap().1, report);
        assert!(Feedback::parse(&line, None).is_err());
        for bad in [
            ":24:510:820",
            ":25:0:820",
            ":25:600:480",
            ":25:480:800",
            ":0:0:0",
        ] {
            assert!(
                Feedback::parse(&format!("S 55 850 42 CAL:Done{bad}"), Some(Role::Cpu)).is_err()
            );
        }
    }
}
