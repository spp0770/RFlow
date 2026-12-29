//! A fixed, rolling window of firmware-controlled speeds. Positive evidence
//! can veto control. Lack of evidence can never make a header writable.
pub const READS: usize = 10;
pub const FAST_TACH: u32 = 2400;
pub const FAST_WARNING: &str = "Possible pump or high-speed fan. Monitoring only.";

#[derive(Default, Clone)]
pub struct Pattern {
    speeds: [u16; READS],
    next: usize,
    fast: bool,
    steady: bool,
    low_run: u8,
    ramp: u8,
    recent_idle: u8,
}
impl Pattern {
    pub const PAIRED_MAX: u32 = 2150;
    pub fn blocked(&self, paired: bool) -> bool {
        // Only a previously approved physical header with a separately
        // checked pump and a full window below the pump band qualifies.
        self.fast
            || if paired && self.speeds[READS - 1] != 0 {
                !self.pair_window()
            } else {
                self.steady
            }
    }
    pub fn pair_window(&self) -> bool {
        self.speeds
            .iter()
            .all(|&n| (300..=Self::PAIRED_MAX).contains(&u32::from(n)))
    }
    pub fn settled(&self) -> bool {
        !self.fast && usize::from(self.low_run) >= READS
    }
    pub fn observe(&mut self, rpm: u32) -> bool {
        if self.fast {
            return true;
        }
        if rpm >= FAST_TACH {
            self.fast = true;
        } else if rpm < 150 {
            *self = Self {
                steady: self.steady,
                ..Self::default()
            };
        } else {
            // A radiator can settle at high speed after a clear ramp. Only
            // discount that plateau after sustained low idle AND intermediate
            // speeds. A jump, dropout or old baseline cannot clear a veto.
            self.recent_idle = self.recent_idle.saturating_sub(1);
            if (300..=1000).contains(&rpm) {
                self.low_run = self.low_run.saturating_add(1);
                if self.low_run >= 8 {
                    self.recent_idle = 160;
                    self.ramp = 0;
                }
            } else {
                self.low_run = 0;
                let previous = self.speeds[(self.next + READS - 1) % READS] as u32;
                if self.recent_idle > 0 && (1001..1700).contains(&rpm) && rpm > previous {
                    self.ramp = self.ramp.saturating_add(1);
                }
            }
            self.speeds[self.next] = rpm as u16;
            self.next = (self.next + 1) % READS;
            if self.speeds[READS - 1] != 0 {
                let lo = *self.speeds.iter().min().unwrap();
                let hi = *self.speeds.iter().max().unwrap();
                // A sustained high baseline, or a mid-speed plateau with
                // <= 4% spread. Fast or fixed-speed fans can also match.
                let ramped = self.recent_idle > 0 && self.ramp >= 3 && lo >= 1600;
                if self.settled() {
                    self.steady = false;
                } else if !ramped && (lo >= 1700 || lo >= 1200 && (hi - lo) * 25 <= hi) {
                    self.steady = true;
                }
            }
        }
        self.blocked(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_and_flat_speeds_latch_even_after_a_drop() {
        for run in [[1210, 1250].repeat(5), [1720, 2130].repeat(5), vec![2400]] {
            let mut p = Pattern::default();
            for speed in &run[..run.len() - 1] {
                assert!(!p.observe(*speed));
            }
            assert!(p.observe(*run.last().unwrap()));
            assert!(p.observe(0));
            assert!(p.observe(700));
        }
    }
    #[test]
    fn speed_alone_requires_a_full_cooldown_or_an_independently_checked_pair() {
        for speed in [1250, 1709, 1714, 2090] {
            let mut p = Pattern::default();
            for rpm in [speed; READS] {
                p.observe(rpm);
            }
            assert!(p.blocked(false));
            assert!(!p.blocked(true));
            for rpm in [700; READS - 1]
                .into_iter()
                .chain([0])
                .chain([700; READS - 1])
            {
                assert!(p.observe(rpm));
            }
            assert!(!p.observe(700));
        }
        let mut p = Pattern::default();
        for r in [2200; READS] {
            p.observe(r);
        }
        assert!(p.blocked(true));
        for n in [2400, 0].into_iter().chain([700; 2 * READS]) {
            assert!(p.observe(n) && p.blocked(true));
        }
    }
    #[test]
    fn idle_then_gradual_ramp_is_different_from_a_high_baseline() {
        let mut p = Pattern::default();
        for speed in [820; 12]
            .into_iter()
            .chain([1020, 1100, 1250, 1440, 1550, 1840])
            .chain([2084; 90])
        {
            assert!(!p.observe(speed));
        }
        assert!(p.observe(2400));
        for ramp in [
            vec![820; 10],
            vec![820; 10]
                .into_iter()
                .chain([1100, 1200, 1450, 0])
                .collect(),
        ] {
            let mut p = Pattern::default();
            for speed in ramp.into_iter().chain([2100; READS]) {
                p.observe(speed);
            }
            assert!(p.observe(790));
        }
    }
    #[test]
    fn brief_fan_bursts_or_incomplete_plateaus_do_not_match() {
        let mut p = Pattern::default();
        for speed in [650, 700, 1400, 2103, 1995, 1460, 900, 0, 1450, 1455].repeat(5) {
            assert!(!p.observe(speed));
        }
        for _ in 0..7 {
            assert!(!p.observe(1450));
        }
        assert!(p.observe(1440));
    }
}
