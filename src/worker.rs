//! Both platforms enforce the same safety rules in a process independent of the UI.
//! No request can specify a port, a register, a device path or a raw driver operation.
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

pub type Result<T> = std::result::Result<T, String>;
const TIMEOUT: Duration = Duration::from_millis(2200);
pub const FAST_TACH: u32 = 2400;
pub const FAST_WARNING: &str = "Possible pump or high-speed fan. Monitoring only.";

pub trait Hardware {
    fn describe(&self) -> String;
    fn select(&self, index: usize, gaming: bool) -> Result<()>;
    // Return the hottest selected sensor in millidegrees Celsius and the selected RPM.
    fn sample(&mut self, index: usize, gaming: bool) -> Result<(u32, u32)>;
    fn apply(&mut self, index: usize, duty: u32) -> Result<()>;
    fn restore(&mut self, index: usize) -> Result<()>;

    fn serve(
        &mut self,
        open: &str,
        mut read: impl FnMut() -> Result<Option<String>>,
        mut send: impl FnMut(String) -> Result<()>,
    ) -> Result<()> {
        let args: Vec<_> = open.split_whitespace().collect();
        let ["OPEN", index, mix @ ("0" | "1")] = args.as_slice() else {
            return Err("Invalid sensor request".into());
        };
        let index = index.parse().map_err(|_| "Invalid fan")?;
        let gaming = *mix == "1";
        self.select(index, gaming)?;
        let mut healthy = 0u8;
        let mut fast_while_passive = false;
        let mut active = false;
        let mut hot = false;
        let mut last = Instant::now();
        let mut wall = SystemTime::now();
        let result = (|| {
            while let Some(cmd) = read()? {
                if cmd == "STOP" {
                    break;
                }
                // Wall time also detects suspend on Linux, where CLOCK_MONOTONIC pauses.
                if last.elapsed() > TIMEOUT || wall.elapsed().map_or(true, |d| d > TIMEOUT) {
                    return Err("Controller heartbeat expired".into());
                }
                last = Instant::now();
                wall = SystemTime::now();
                let (raw, rpm) = self.sample(index, gaming)?;
                if !(10000..=115000).contains(&raw) || rpm > 30000 {
                    return Err("Invalid temperature or RPM".into());
                }
                let spinning = (150..=10000).contains(&rpm);
                fast_while_passive |= !active && rpm >= FAST_TACH;
                let mut duty = 0;
                if cmd == "READ" && !active {
                    healthy = if spinning {
                        healthy.saturating_add(1)
                    } else {
                        0
                    };
                } else if let Some(s) = cmd.strip_prefix("SET ")
                    && healthy >= 3
                    && spinning
                {
                    if fast_while_passive {
                        return Err(FAST_WARNING.into());
                    }
                    let n = s.parse::<u32>().map_err(|_| "Invalid duty")?;
                    if !(40..=100).contains(&n)
                        || last.elapsed() > Duration::from_secs(1)
                        || wall.elapsed().map_or(true, |d| d > Duration::from_secs(1))
                    {
                        return Err("Invalid or stale request".into());
                    }
                    hot = raw >= 83000 || (hot && raw >= 76000);
                    let floor = if !active || hot {
                        100
                    } else if raw >= 80000 {
                        90
                    } else if raw >= 78000 {
                        75
                    } else {
                        40
                    };
                    duty = n.max(floor);
                    self.apply(index, duty)?;
                    active = true;
                } else {
                    return Err("Fan stalled or invalid control request".into());
                }
                send(format!("S {:.3} {rpm} {duty}", raw as f32 / 1000.))?;
            }
            Ok(())
        })();
        // Always run the restore path, including partial writes, EOF and send failures.
        self.restore(index)?;
        if active && let Err(e) = &result {
            return Err(format!("RESTORED {e}"));
        }
        result
    }
}

pub fn run(mut inventory: Result<impl Hardware>, list: bool) -> Result<()> {
    let result = (|| {
        let hw = inventory.as_mut().map_err(|e| e.clone())?;
        writeln!(io::stdout(), "{}", hw.describe()).map_err(|e| e.to_string())?;
        if list {
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(io::Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let receive = |limit| match rx.recv_timeout(limit) {
            Ok(cmd) => Ok(Some(cmd)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(_) => Err("Controller heartbeat expired".to_string()),
        };
        let Some(open) = receive(Duration::from_secs(120))? else {
            return Ok(());
        };
        hw.serve(
            &open,
            || receive(TIMEOUT),
            |msg| writeln!(io::stdout(), "{msg}").map_err(|e| e.to_string()),
        )?;
        let _ = writeln!(io::stdout(), "DONE");
        Ok(())
    })();
    if let Err(e) = &result {
        let _ = writeln!(io::stdout(), "ERROR {e}");
    }
    result
}
