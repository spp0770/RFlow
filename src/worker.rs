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

pub const MAX_FANS: usize = 8;
struct Channel {
    index: usize,
    group: usize,
    gaming: bool,
    healthy: u8,
    fast: bool,
    hot: bool,
    temperature: u32,
    rpm: u32,
    duty: u32,
    started: bool,
}

pub trait Hardware {
    fn accepts(&self, _cmd: &str) -> bool {
        true
    }
    fn standby(&self, _index: usize) -> bool {
        false
    }
    fn minimum(&self, _index: usize) -> u32 {
        40
    }
    // Only verified graphics-driver outputs bypass the motherboard pump heuristic.
    fn graphics_fan(&self, _index: usize) -> bool {
        false
    }
    fn writable(&self, index: usize) -> Result<()>;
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
        if !self.accepts(open) {
            return Err("The approved fan selection changed.".into());
        }
        let mut args = open.split_whitespace();
        if args.next() != Some("OPEN") {
            return Err("Invalid sensor request".into());
        }
        let mut channels: Vec<Channel> = Vec::new();
        while let Some(id) = args.next() {
            let (id, group) = if let Some((id, slot)) = id.split_once(':') {
                (
                    id,
                    slot.parse::<usize>()
                        .ok()
                        .filter(|n| *n < MAX_FANS)
                        .ok_or("Invalid group")?,
                )
            } else {
                (id, channels.len())
            };
            let index = id.parse().map_err(|_| "Invalid fan")?;
            let gaming = match args.next() {
                Some("0") => false,
                Some("1") => true,
                _ => return Err("Invalid sensor request".into()),
            };
            if channels.len() >= MAX_FANS || channels.iter().any(|c| c.index == index) {
                return Err("Duplicate fan or too many fans".into());
            }
            self.select(index, gaming)?;
            channels.push(Channel {
                index,
                group,
                gaming,
                healthy: 0,
                fast: false,
                hot: false,
                temperature: 0,
                rpm: 0,
                duty: 0,
                started: false,
            });
        }
        if channels.is_empty() {
            return Err("Select a fan".into());
        }
        let mut active = false;
        let mut last = Instant::now();
        let mut wall = SystemTime::now();
        let result: Result<()> = (|| {
            while let Some(cmd) = read()? {
                if cmd == "STOP" {
                    break;
                }
                if last.elapsed() > TIMEOUT || wall.elapsed().map_or(true, |d| d > TIMEOUT) {
                    return Err("Controller heartbeat expired".into());
                }
                last = Instant::now();
                wall = SystemTime::now();
                let mut fields = cmd.split_whitespace();
                let setting = match fields.next() {
                    Some("SET") => true,
                    Some("READ") if !active => false,
                    _ => return Err("Invalid control request".into()),
                };
                // Sample and validate the whole batch before the first write.
                for c in &mut channels {
                    let (raw, rpm) = self.sample(c.index, c.gaming)?;
                    if !(10000..=115000).contains(&raw) || rpm > 30000 {
                        return Err("Invalid temperature or RPM".into());
                    }
                    c.temperature = raw;
                    c.rpm = rpm;
                    let spinning = (150..=10000).contains(&rpm);
                    c.fast |= !active && !self.graphics_fan(c.index) && rpm >= FAST_TACH;
                    if !setting {
                        c.healthy = if spinning {
                            c.healthy.saturating_add(1)
                        } else {
                            0
                        };
                        continue;
                    }
                    if c.fast {
                        return Err(FAST_WARNING.into());
                    }
                    self.writable(c.index)?;
                    let n = fields
                        .next()
                        .and_then(|f| f.parse::<u32>().ok())
                        .filter(|v| (40..=100).contains(v))
                        .ok_or("Invalid duty")?;
                    // Only a previously approved zero-RPM GPU can wait for
                    // firmware to spin it up. A stall after takeover is a fault.
                    if !c.started
                        && self.graphics_fan(c.index)
                        && self.standby(c.index)
                        && (!spinning || c.healthy < 3)
                    {
                        if rpm > 10000 {
                            return Err("Invalid GPU RPM".into());
                        }
                        c.healthy = if spinning { c.healthy + 1 } else { 0 };
                        c.duty = 0;
                        continue;
                    }
                    if c.healthy < 3 || !spinning {
                        return Err("Fan stalled or invalid control request".into());
                    }
                    c.hot = raw >= 83000 || c.hot && raw >= 76000;
                    let floor = if !c.started || c.hot {
                        100
                    } else if raw >= 80000 {
                        90
                    } else if raw >= 78000 {
                        75
                    } else {
                        40
                    };
                    c.duty = n.max(floor).max(self.minimum(c.index));
                }
                if fields.next().is_some() {
                    return Err("Unexpected command data".into());
                }
                if setting {
                    // Propagate emergency floors from the newest raw samples
                    // to the entire group, even between two dashboard ticks.
                    let mut demand = [0; MAX_FANS];
                    for c in &channels {
                        demand[c.group] = demand[c.group].max(c.duty);
                    }
                    for c in &mut channels {
                        if c.duty == 0 {
                            continue;
                        }
                        c.duty = demand[c.group];
                        if last.elapsed() > Duration::from_secs(1)
                            || wall.elapsed().map_or(true, |d| d > Duration::from_secs(1))
                        {
                            return Err("Stale control batch".into());
                        }
                        active = true;
                        self.apply(c.index, c.duty)?;
                        c.started = true;
                    }
                }
                use std::fmt::Write as _;
                let mut reply = String::with_capacity(channels.len() * 24);
                for c in &channels {
                    if !reply.is_empty() {
                        reply.push('|')
                    }
                    let _ = write!(
                        reply,
                        "S {:.3} {} {}",
                        c.temperature as f32 / 1000.,
                        c.rpm,
                        c.duty
                    );
                }
                send(reply)?;
            }
            Ok(())
        })();
        // Even a partially applied batch must unwind every output. A failed
        // restore must never prevent attempts on the remaining independent fans.
        let mut failure = None;
        for c in channels.iter().rev() {
            if let Err(e) = self.restore(c.index) {
                failure = Some(e);
            }
        }
        if let Some(e) = failure {
            return Err(format!("Restore unverified. Check all selected fans. {e}"));
        }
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
