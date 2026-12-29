//! Control only through the installed driver's fan API. Discovery never changes
//! a fan policy. A sensor index from the dashboard is never used for writes.
mod nvml;
#[cfg(windows)]
use crate::worker::Hardware;
use crate::worker::Result;

const STOPPED: &str = "Wait for the GPU fan to spin, then rescan.";
pub trait Driver {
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
    pub fn describe(&self, lines: &mut String, id: usize) {
        use std::fmt::Write;
        let _ = writeln!(
            lines,
            "G\t{id}\t{}\t{}\t{}",
            self.name,
            self.initial,
            self.reason.as_deref().unwrap_or("-")
        );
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
        if !(40..=100).contains(&duty) || (!self.touched && duty != 100) {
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
    fn minimum(&self, index: usize) -> u32 {
        if self.paired_cpu == Some(index) {
            42
        } else {
            40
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
    }
    impl Driver for Rc<State> {
        fn sample(&self) -> Result<(u32, u32)> {
            Ok((62000, self.rpm.get()))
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
    #[test]
    fn protected_rack_waits_for_gpu_then_restores_on_stall() {
        struct Board(Vec<u32>);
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
