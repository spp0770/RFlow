//! Control only through the installed driver's fan API. Discovery never changes
//! a fan policy. A sensor index from the dashboard is never used for writes.
mod nvml;
#[cfg(windows)]
use crate::worker::Hardware;
use crate::worker::{Nvidia, Result};

const STOPPED: &str = "Wait for the GPU fan to spin, then rescan.";
pub trait Driver {
    fn nvidia(&self) -> Option<Nvidia> {
        None
    }
    #[cfg(windows)]
    fn identity(&self) -> Option<String> {
        None
    }
    fn sample(&self) -> Result<(u32, u32)>;
    // None means driver-managed. A manual policy MUST have readable target duty.
    fn target(&self) -> Result<Option<u32>>;
    fn set(&self, percent: u32) -> Result<()>;
    fn reset(&self) -> Result<()>;
}

pub struct Fan {
    name: String,
    initial: u32,
    driver: Box<dyn Driver>,
    last: Option<u32>,
    touched: bool,
    reason: Option<String>,
}
impl Fan {
    pub fn nvml(&self) -> Option<Nvidia> {
        self.driver.nvidia()
    }
    pub fn describe(&self, lines: &mut String, id: usize) {
        use std::fmt::Write;
        let _ = write!(
            lines,
            "G\t{id}\t{}\t{}\t{}",
            self.name,
            self.initial,
            self.reason.as_deref().unwrap_or("-")
        );
        if let Some(nv) = self.nvml() {
            let _ = write!(lines, "\tNVML:{}", nv.minimum);
        }
        lines.push('\n');
    }
    pub fn probe(name: String, driver: impl Driver + 'static) -> Option<Self> {
        let (temp, rpm) = driver.sample().ok()?;
        if !(10000..=115000).contains(&temp) || rpm > 30000 {
            return None;
        }
        let upper = name.to_ascii_uppercase();
        let reason = match driver.target() {
            _ if ["PUMP", "AIO", "LIQUID", "WATERFORCE", "HYBRID"]
                .iter()
                .any(|key| upper.contains(key)) =>
            {
                Some("Possible liquid-cooled GPU. Monitoring only.".into())
            }
            Ok(None) if (150..=10000).contains(&rpm) => None,
            Ok(None) => Some(STOPPED.into()),
            Ok(Some(_)) => Some("GPU fan already under manual control.".into()),
            Err(e) => Some(e),
        };
        Some(Self {
            name,
            initial: rpm,
            driver: Box::new(driver),
            last: None,
            touched: false,
            reason,
        })
    }
    pub fn check(&self) -> Result<()> {
        if let Some(e) = &self.reason {
            return Err(e.clone());
        }
        if self.driver.target()? != self.last {
            return Err("GPU fan policy changed. Check for another controller.".into());
        }
        Ok(())
    }
    pub fn apply(&mut self, duty: u32) -> Result<()> {
        let min = self.nvml().map_or(40, |n| u32::from(n.minimum));
        if !(min..=100).contains(&duty) || (!self.touched && duty != 100) {
            return Err("Invalid GPU fan request".into());
        }
        self.check()?;
        if self.last != Some(duty) {
            // A driver can change policy before reporting an error.
            self.touched = true;
            self.driver.set(duty)?;
            self.last = Some(duty);
            self.check()?;
        }
        Ok(())
    }
    pub fn restore(&mut self) -> Result<()> {
        if !self.touched {
            return Ok(());
        }
        for _ in 0..3 {
            if self.driver.target() == Ok(None)
                || self.driver.reset().is_ok() && self.driver.target() == Ok(None)
            {
                self.touched = false;
                self.last = None;
                return Ok(());
            }
        }
        // Never knowingly leave a low manual target when reset was rejected.
        if matches!(self.driver.target(), Ok(Some(_))) {
            let _ = self.driver.set(100);
        }
        Err(format!(
            "Check {}. Automatic GPU control could not be verified.",
            self.name
        ))
    }
}
impl Drop for Fan {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[cfg(any(test, target_os = "linux"))]
impl Fan {
    pub fn label(&self) -> &str {
        &self.name
    }
    pub fn sample(&self) -> Result<(u32, u32)> {
        self.driver.sample()
    }
}
pub fn nvidia() -> Vec<Fan> {
    nvml::discover()
}

/// A single worker owns both motherboard and graphics channels. Added fans
/// follow the platform inventory and keep their original driver handles.
#[cfg(windows)]
pub struct Rack<H> {
    pub base: H,
    pub offset: usize,
    pub extra: Vec<Fan>,
    pub private_ids: bool,
    pub approved: Option<String>,
    pub paired_cpu: Option<usize>,
}
#[cfg(windows)]
impl Fan {
    pub fn allow_idle(&mut self) {
        if self.initial == 0
            && self.reason.as_deref() == Some(STOPPED)
            && self.driver.target() == Ok(None)
        {
            self.reason = None;
        }
    }
}
#[cfg(windows)]
impl<H: Hardware> Hardware for Rack<H> {
    fn role(&self, index: usize) -> Option<crate::worker::calibration::Role> {
        if index < self.offset {
            self.base.role(index)
        } else {
            None
        }
    }
    fn saved_limit(&self, index: usize) -> Option<crate::worker::calibration::Limit> {
        if index < self.offset {
            self.base.saved_limit(index)
        } else {
            None
        }
    }
    fn apply_low(&mut self, index: usize, duty: u32) -> Result<()> {
        if index >= self.offset {
            return Err("GPU calibration is unavailable".into());
        }
        self.base.apply_low(index, duty)
    }
    fn accepts(&self, cmd: &str) -> bool {
        self.approved.as_ref().is_none_or(|line| line == cmd)
    }
    fn standby(&self, index: usize) -> bool {
        self.approved.is_some() && self.graphics_fan(index)
    }
    fn paired_fan(&self, index: usize) -> bool {
        index < self.offset && self.base.paired_fan(index)
    }
    fn cpu_trip(&self) -> u8 {
        self.base.cpu_trip()
    }
    fn gpu_temperatures(&mut self, out: &mut crate::worker::GpuTemps) {
        self.base.gpu_temperatures(out)
    }
    fn nvidia(&self, index: usize) -> Option<Nvidia> {
        self.extra.get(index.checked_sub(self.offset)?)?.nvml()
    }
    fn minimum(&self, index: usize) -> u32 {
        if self.paired_cpu == Some(index) {
            42
        } else {
            self.nvidia(index).map_or(40, |n| u32::from(n.minimum))
        }
    }
    fn describe(&self) -> String {
        let mut lines = self.base.describe();
        if self.extra.is_empty() {
            return lines;
        }
        lines.truncate(lines.len() - "READY".len());
        for (i, f) in self.extra.iter().enumerate() {
            f.describe(&mut lines, self.offset + i);
            if self.private_ids
                && let Some(key) = f.driver.identity()
            {
                lines.pop();
                lines.push('\t');
                lines.push_str(&key);
                lines.push('\n');
            }
        }
        lines.push_str("READY");
        lines
    }
    fn select(&self, index: usize, gaming: bool) -> Result<()> {
        if index < self.offset {
            self.base.select(index, gaming)
        } else if index - self.offset < self.extra.len() && !gaming {
            Ok(())
        } else {
            Err("Unknown graphics fan or sensor".into())
        }
    }
    fn graphics_fan(&self, index: usize) -> bool {
        index >= self.offset || self.base.graphics_fan(index)
    }
    fn writable(&self, index: usize) -> Result<()> {
        if index < self.offset {
            self.base.writable(index)
        } else {
            self.extra[index - self.offset].check()
        }
    }
    fn sample(&mut self, index: usize) -> Result<(u32, u32)> {
        if index < self.offset {
            self.base.sample(index)
        } else {
            self.extra[index - self.offset].driver.sample()
        }
    }
    fn apply(&mut self, index: usize, duty: u32) -> Result<()> {
        if index < self.offset {
            self.base.apply(index, duty)
        } else {
            self.extra[index - self.offset].apply(duty)
        }
    }
    fn restore(&mut self, index: usize) -> Result<()> {
        if index < self.offset {
            self.base.restore(index)
        } else {
            self.extra[index - self.offset].restore()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};
    #[derive(Default)]
    struct State {
        target: Cell<Option<u32>>,
        writes: Cell<u32>,
        resets: Cell<u32>,
        fail_set: Cell<bool>,
        fail_reset: Cell<bool>,
        rpm: Cell<u32>,
        nvml: Cell<Option<Nvidia>>,
        next: Cell<Option<(u32, u32)>>,
    }
    impl Driver for Rc<State> {
        fn nvidia(&self) -> Option<Nvidia> {
            self.nvml.get()
        }
        fn sample(&self) -> Result<(u32, u32)> {
            Ok(self.next.take().unwrap_or((62000, self.rpm.get())))
        }
        fn target(&self) -> Result<Option<u32>> {
            Ok(self.target.get())
        }
        fn set(&self, duty: u32) -> Result<()> {
            self.writes.set(self.writes.get() + 1);
            self.target.set(Some(duty));
            if self.fail_set.get() {
                Err("lost reply".into())
            } else {
                Ok(())
            }
        }
        fn reset(&self) -> Result<()> {
            self.resets.set(self.resets.get() + 1);
            if self.fail_reset.get() {
                return Err("reset failed".into());
            }
            self.target.set(None);
            Ok(())
        }
    }
    #[test]
    fn liquid_cooling_label_vetoes_even_an_idle_graphics_channel() {
        for speed in [0, 950] {
            let (driver, _) = probe(speed, None);
            let mut f = Fan::probe("GPU / AIO pump".into(), driver.clone()).unwrap();
            #[cfg(windows)]
            f.allow_idle();
            assert!(f.apply(100).is_err());
            assert_eq!(driver.writes.get(), 0);
        }
    }
    fn probe(rpm: u32, manual: Option<u32>) -> (Rc<State>, Fan) {
        let s = Rc::new(State::default());
        s.rpm.set(rpm);
        s.target.set(manual);
        let f = Fan::probe("test GPU".into(), s.clone()).unwrap();
        assert_eq!(s.writes.get(), 0);
        assert_eq!(s.resets.get(), 0);
        (s, f)
    }
    #[cfg(windows)]
    struct Board(Vec<u32>);
    #[cfg(windows)]
    impl Hardware for Board {
        fn writable(&self, i: usize) -> Result<()> {
            assert_eq!(i, 0);
            Ok(())
        }
        fn describe(&self) -> String {
            unreachable!()
        }
        fn select(&self, i: usize, _: bool) -> Result<()> {
            self.writable(i)
        }
        fn sample(&mut self, _: usize) -> Result<(u32, u32)> {
            Ok((53000, 900))
        }
        fn apply(&mut self, i: usize, n: u32) -> Result<()> {
            self.writable(i)?;
            self.0.push(n);
            Ok(())
        }
        fn restore(&mut self, i: usize) -> Result<()> {
            self.apply(i, 0)
        }
    }
    #[cfg(windows)]
    #[test]
    fn protected_rack_waits_for_gpu_then_restores_on_stall() {
        let (s, mut fan) = probe(0, None);
        fan.allow_idle();
        let approved = "OPEN 0:0 0 1:1 0";
        let mut rack = Rack {
            base: Board(vec![]),
            offset: 1,
            extra: vec![fan],
            private_ids: true,
            approved: Some(approved.into()),
            paired_cpu: Some(0),
        };
        for cmd in ["OPEN 0 0", "OPEN 0:0 0 1:0 0", "OPEN 0:0 0 1:1 0 2:2 0"] {
            assert!(rack.serve(cmd, || Ok(None), |_| Ok(())).is_err());
        }
        let mut i = 0;
        let error = rack
            .serve(
                approved,
                || {
                    i += 1;
                    if i == crate::worker::READS + 3 {
                        s.rpm.set(1750);
                    }
                    if i == crate::worker::READS + 8 {
                        s.rpm.set(0);
                    }
                    assert!(i <= crate::worker::READS + 8);
                    Ok(Some(
                        if i <= crate::worker::READS {
                            "READ"
                        } else {
                            "SET 40 48"
                        }
                        .into(),
                    ))
                },
                |_| Ok(()),
            )
            .unwrap_err();
        assert!(error.starts_with("RESTORED "));
        assert_eq!(rack.base.0, [100, 42, 42, 42, 42, 42, 42, 0]);
        assert_eq!(
            (s.writes.get(), s.resets.get(), s.target.get()),
            (2, 1, None)
        );
        let (_, mut manual) = probe(0, Some(55));
        manual.allow_idle();
        assert!(manual.check().is_err());
    }
    #[test]
    fn nvml_floor_requires_supported_driver_and_initial_full_speed() {
        let (s, mut fan) = probe(1100, None);
        s.nvml.set(Some(Nvidia {
            card: 0,
            minimum: 35,
        }));
        assert!(fan.apply(35).is_err());
        fan.apply(100).unwrap();
        assert!(fan.apply(34).is_err());
        fan.apply(35).unwrap();
        assert_eq!(s.target.get(), Some(35));
        let (_, mut generic) = probe(950, None);
        generic.apply(100).unwrap();
        assert!(generic.apply(39).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn zero_recheck_returns_only_the_affected_card_and_never_rearms_it() {
        use crate::worker::READS;
        let (first, a) = probe(900, None);
        let (second, b) = probe(940, None);
        let (other, c) = probe(950, None);
        for (driver, card) in [(&first, 0), (&second, 0), (&other, 1)] {
            driver.nvml.set(Some(Nvidia { card, minimum: 30 }));
        }
        let mut rack = Rack {
            base: Board(vec![]),
            offset: 1,
            extra: vec![a, b, c],
            private_ids: false,
            approved: None,
            paired_cpu: Some(0),
        };
        let mut n = 0;
        let mut replies = Vec::new();
        rack.serve(
            "OPEN 0:0 0 1:1 0 2:2 0 3:3 0",
            || {
                n += 1;
                if n <= READS {
                    return Ok(Some("READ".into()));
                }
                match n - READS {
                    2 => second.next.set(Some((62000, 0))), // one missed report
                    3 => {
                        assert_eq!(second.target.get(), Some(30));
                        assert_eq!(second.resets.get(), 0);
                        second.rpm.set(0);
                    }
                    4 => {
                        assert_eq!(
                            (first.target.get(), second.target.get(), other.target.get()),
                            (None, None, Some(34))
                        );
                        second.rpm.set(1020);
                    }
                    5 => {
                        assert_eq!((first.writes.get(), second.writes.get()), (2, 2));
                        assert_eq!(other.resets.get(), 0);
                        return Ok(None);
                    }
                    _ => {}
                }
                Ok(Some("SET 40 33 30 34".into()))
            },
            |line| {
                replies.push(line);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(rack.base.0, [100, 42, 42, 42, 0]);
        assert_eq!(first.resets.get(), 1);
        assert_eq!(second.resets.get(), 1);
        assert_eq!(other.resets.get(), 1);
        assert_eq!(
            replies[READS + 2],
            "S 53.000 900 42|S 62.000 900 0 NVIDIA_AUTO|S 62.000 0 0 NVIDIA_AUTO|S 62.000 950 34"
        );
        assert!(replies[READS + 3].contains("1020 0 NVIDIA_AUTO"));
    }

    #[cfg(windows)]
    #[test]
    fn zero_never_masks_an_unverified_reset_policy_change_or_bad_sample() {
        use crate::worker::READS;
        for case in ["reset", "policy", "bad tach", "bad temp", "hot"] {
            let (s, fan) = probe(1000, None);
            s.nvml.set(Some(Nvidia {
                card: 0,
                minimum: 30,
            }));
            let mut rack = Rack {
                base: Board(vec![]),
                offset: 1,
                extra: vec![fan],
                private_ids: false,
                approved: None,
                paired_cpu: None,
            };
            let mut n = 0;
            let result = rack.serve(
                "OPEN 0:0 0 1:0 0",
                || {
                    n += 1;
                    if n <= READS {
                        return Ok(Some("READ".into()));
                    }
                    if n == READS + 2 {
                        s.rpm.set(0);
                        match case {
                            "reset" => s.fail_reset.set(true),
                            "policy" => s.target.set(Some(60)),
                            "bad tach" => {
                                s.rpm.set(149);
                                s.next.set(Some((62000, 0)));
                            }
                            "bad temp" => s.next.set(Some((0, 0))),
                            "hot" => s.next.set(Some((86000, 0))),
                            _ => unreachable!(),
                        }
                    }
                    Ok((n <= READS + 2).then(|| "SET 45 45".into()))
                },
                |_| Ok(()),
            );
            if case == "hot" {
                result.unwrap();
                assert_eq!(rack.base.0, [100, 100, 0]);
                assert_eq!(s.target.get(), None);
            } else {
                let message = result.unwrap_err();
                assert_eq!(rack.base.0, [100, 0]);
                if case == "reset" {
                    assert!(message.contains("Restore unverified"));
                    assert_eq!(s.target.get(), Some(100));
                } else {
                    assert!(message.starts_with("RESTORED "));
                    assert_eq!(s.target.get(), None);
                }
            }
        }
    }

    #[test]
    fn stopped_and_manually_owned_gpu_fans_are_read_only() {
        for (rpm, mode) in [(0, None), (2100, Some(56))] {
            let (s, mut f) = probe(rpm, mode);
            assert!(f.apply(100).is_err());
            drop(f);
            assert_eq!((s.writes.get(), s.resets.get()), (0, 0));
        }
    }
    #[test]
    fn gpu_checks_ownership_and_skips_redundant_writes() {
        let (s, mut f) = probe(2900, None);
        assert!(f.apply(42).is_err());
        for v in [100, 100, 60, 60] {
            f.apply(v).unwrap()
        }
        assert_eq!(s.writes.get(), 2);
        s.target.set(Some(89));
        assert!(f.apply(42).is_err());
        assert_eq!(s.target.get(), Some(89));
        f.restore().unwrap();
        drop(f);
        assert_eq!((s.target.get(), s.resets.get()), (None, 1));
    }
    #[test]
    fn partial_gpu_takeover_unwinds_and_rejected_reset_is_reported() {
        let (s, mut f) = probe(2600, None);
        s.fail_set.set(true);
        assert!(f.apply(100).is_err());
        f.restore().unwrap();
        assert_eq!(s.target.get(), None);
        s.fail_set.set(false);
        f.apply(100).unwrap();
        f.apply(42).unwrap();
        s.fail_reset.set(true);
        assert!(f.restore().is_err());
        assert_eq!(s.target.get(), Some(100));
        s.fail_reset.set(false);
        drop(f);
        assert_eq!(s.target.get(), None);
    }
}
