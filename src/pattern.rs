//! A fixed, rolling window of firmware-controlled speeds. Positive evidence
//! can veto control. Lack of evidence can never make a header writable.
pub const READS: usize = 10;
pub const FAST_TACH: u32 = 2400;
pub const FAST_WARNING: &str = "Possible pump or high-speed fan. Monitoring only.";

#[derive(Default, Clone)]
pub struct Pattern {
    speeds: [u16; READS],
    next: usize,
    suspect: bool,
    low_run: u8,
    ramp: u8,
    recent_idle: u8,
}
impl Pattern {
    pub fn observe(&mut self, rpm: u32) -> bool {
        if self.suspect {
            return true;
        }
        if rpm >= FAST_TACH {
            self.suspect = true;
        } else if rpm < 150 {
            *self = Self::default();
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
                self.suspect = !ramped && (lo >= 1700 || lo >= 1200 && (hi - lo) * 25 <= hi);
            }
        }
        self.suspect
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
