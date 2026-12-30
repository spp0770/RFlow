//! Both deadlines measure elapsed time including suspend. Local clock changes
//! (including time service corrections) must never look like a stalled worker.
use super::Result;
use std::time::Duration;

// Rust's Windows Instant uses QueryPerformanceCounter, which includes sleep.
// On Linux Instant uses CLOCK_MONOTONIC, which stops during suspend.
#[derive(Clone, Copy)]
pub(super) struct Stamp(
    #[cfg(windows)] std::time::Instant,
    #[cfg(target_os = "linux")] Duration,
);

impl Stamp {
    #[cfg(windows)]
    pub(super) fn now() -> Result<Self> {
        Ok(Self(std::time::Instant::now()))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn now() -> Result<Self> {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: ts is writable for the call. Only use the result on success.
        if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) } != 0
            || ts.tv_sec < 0
            || !(0..1_000_000_000).contains(&ts.tv_nsec)
        {
            return Err("System uptime unavailable. Check cooling.".into());
        }
        Ok(Self(Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)))
    }

    pub(super) fn expired_since(self, start: Self, limit: Duration) -> bool {
        #[cfg(windows)]
        let elapsed = self.0.checked_duration_since(start.0);
        #[cfg(target_os = "linux")]
        let elapsed = self.0.checked_sub(start.0);
        // A broken elapsed-time source cannot authorize a hardware write.
        elapsed.is_none_or(|dt| dt > limit)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MAX_BATCH, TIMEOUT};
    use super::*;

    #[test]
    fn time_sync_during_a_normal_cycle_does_not_expire_either_deadline() {
        // Regression: a 1.629254 s wall-clock step made a 750 ms request look
        // 2.379254 s old. The same step during sensor reads invalidated writes.
        let step = Duration::from_micros(1_629_254);
        let cycle = Duration::from_millis(750);
        let sampling = Duration::from_millis(25);
        assert!(cycle + step > TIMEOUT && sampling + step > MAX_BATCH);
        let start = Stamp::now().unwrap();
        let received = Stamp(start.0 + cycle);
        let write = Stamp(received.0 + sampling);
        assert!(!received.expired_since(start, TIMEOUT));
        assert!(!write.expired_since(received, MAX_BATCH));
    }

    #[test]
    fn elapsed_gaps_and_timer_regressions_still_expire() {
        let start = Stamp::now().unwrap();
        for limit in [MAX_BATCH, TIMEOUT] {
            let boundary = Stamp(start.0 + limit);
            assert!(!boundary.expired_since(start, limit));
            let late = Stamp(boundary.0 + Duration::from_millis(1));
            assert!(late.expired_since(start, limit));
            assert!(start.expired_since(late, limit));
            assert!(Stamp(start.0 + Duration::from_secs(60)).expired_since(start, limit));
        }
    }
}
