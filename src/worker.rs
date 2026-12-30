//! Both platforms enforce the same safety rules in a process independent of the UI.
//! No request can specify a port, a register, a device path or a raw driver operation.
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    time::{Duration, Instant},
};

#[path = "calibration.rs"]
pub mod calibration;
#[path = "watchdog.rs"]
mod watchdog;
use calibration::{Feedback, Limit, Role};
use watchdog::Stamp;

pub type Result<T> = std::result::Result<T, String>;
const TIMEOUT: Duration = Duration::from_millis(2200);
const MAX_BATCH: Duration = Duration::from_secs(1);
pub const HEARTBEAT: &str = "Controller heartbeat expired";
pub const STALE_BATCH: &str = "Stale control batch";

#[path = "pattern.rs"]
mod pattern;
pub use pattern::{FAST_TACH, FAST_WARNING, Pattern, READS};

/// Each child handles exactly one discovery and one connection. A veto
/// survives a disappearing device or later successful enumeration.
pub struct Screen {
    probe: fn() -> Option<&'static str>,
    veto: Option<&'static str>,
    checked: Instant,
    span: Duration,
}
impl Screen {
    pub fn new(probe: fn() -> Option<&'static str>, span: Duration) -> Self {
        Self {
            probe,
            veto: probe(),
            checked: Instant::now(),
            span,
        }
    }
    fn describe(&self, inventory: String) -> String {
        let Some(reason) = self.veto else {
            return inventory;
        };
        inventory
            .lines()
            .map(|line| {
                if line.starts_with("F\t")
                    && let Some(prefix) = line.strip_suffix("\t-")
                {
                    return format!("{prefix}\t{reason}");
                }
                line.to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn check(&mut self, taking_over: bool) -> Result<()> {
        if taking_over || self.checked.elapsed() >= Duration::from_secs(10) {
            self.veto = self.veto.or_else(self.probe);
            self.checked = Instant::now();
        }
        self.veto.map_or(Ok(()), |s| Err(s.into()))
    }
}

pub const MAX_FANS: usize = 8;

// Only the extra GPU input for a motherboard curve can enter this state.
// A controlled graphics fan always requires its own live temperature and tach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuStatus {
    #[default]
    Ready,
    CpuOnly,
    Partial,
    HotMissing,
}

#[derive(Default)]
pub struct GpuTemps {
    hottest: u32,
    missing: bool,
    hot_missing: bool,
    next: usize,
    // Both backends keep a fixed sensor list for the session and record
    // None in the same slot on failure. Only store thermal alarm state.
    hot: Vec<bool>,
}

impl GpuTemps {
    fn begin(&mut self) {
        self.hottest = 0;
        self.missing = false;
        self.hot_missing = false;
        self.next = 0;
    }

    pub fn record(&mut self, value: Option<u32>) {
        if self.next == self.hot.len() {
            self.hot.push(false);
        }
        let hot = &mut self.hot[self.next];
        self.next += 1;
        if let Some(t @ 10000..=115000) = value {
            self.hottest = self.hottest.max(t);
            *hot = rflow::emergency(*hot, i32::from(rflow::FALLBACK) * 1000 - t as i32);
        } else {
            self.missing = true;
            self.hot_missing |= *hot;
        }
    }

    fn status(&self) -> GpuStatus {
        if self.hot_missing || self.hot[self.next..].contains(&true) {
            // Only a confirmed heat alarm on the missing sensor can
            // keep emergency cooling active. A gap never starts one.
            GpuStatus::HotMissing
        } else if self.hottest == 0 {
            GpuStatus::CpuOnly
        } else if self.missing || self.next != self.hot.len() {
            GpuStatus::Partial
        } else {
            GpuStatus::Ready
        }
    }
}
// An NVML adapter index is meaningful only within this worker's fixed inventory.
#[derive(Clone, Copy)]
pub struct Nvidia {
    pub card: u32,
    pub minimum: u8,
}

struct Channel {
    index: usize,
    group: usize,
    gaming: bool,
    healthy: u8,
    pattern: Pattern,
    passive_since: Option<Instant>,
    hot: bool,
    trip: u8,
    gpu: u32,
    temperature: u32,
    rpm: u32,
    duty: u32,
    started: bool,
    nvidia: Option<Nvidia>,
    driver_auto: bool,
    role: Option<Role>,
    cal: Feedback,
    recheck: Option<calibration::Recheck>,
}

impl Channel {
    fn unexpected_stop(&self) -> bool {
        self.started && !self.driver_auto && self.nvidia.is_some() && self.rpm == 0
    }
}

// Re-read all affected tachometers after a single short pause, never one
// sleep per fan. A heat alarm bypasses the pause. The original batch deadline
// still applies, and no new manual commands are sent during the recheck.
fn recheck_nvidia(
    hw: &mut (impl Hardware + ?Sized),
    channels: &mut [Channel],
    received: Stamp,
) -> Result<()> {
    if !channels.iter().any(|c| c.hot) {
        std::thread::sleep(Duration::from_millis(100));
    }
    for c in channels.iter_mut().filter(|c| c.unexpected_stop()) {
        let (temp, rpm) = hw.sample(c.index)?;
        hw.writable(c.index)?;
        if !(10000..=115000).contains(&temp) || rpm != 0 && !(150..=10000).contains(&rpm) {
            return Err("Invalid NVIDIA temperature or RPM on recheck.".into());
        }
        // A cooler retry cannot erase a heat alarm from the first sample.
        c.temperature = c.temperature.max(temp);
        c.rpm = rpm;
        c.hot = rflow::emergency(c.hot, rflow::margin(c.temperature, c.trip, 0));
    }
    if Stamp::now()?.expired_since(received, MAX_BATCH) {
        return Err(STALE_BATCH.into());
    }
    // A card can have multiple independently controlled outputs. Return
    // every selected sibling, including standby fans, to one authority.
    while let Some(card) = channels
        .iter()
        .find(|c| c.unexpected_stop())
        .and_then(|c| c.nvidia)
        .map(|n| n.card)
    {
        for c in channels
            .iter_mut()
            .filter(|c| c.nvidia.is_some_and(|n| n.card == card))
        {
            if c.started {
                hw.restore(c.index)?;
                c.started = false;
            }
            c.driver_auto = true;
            c.duty = 0;
        }
    }
    // Check the final automatic policy again after all sibling resets.
    for c in channels.iter().filter(|c| c.driver_auto) {
        hw.writable(c.index)?;
    }
    Ok(())
}

pub trait Hardware {
    fn role(&self, _index: usize) -> Option<Role> {
        None
    }
    fn saved_limit(&self, _index: usize) -> Option<Limit> {
        None
    }
    // Separate path for worker-selected calibration steps and measured floors.
    // An ordinary apply() still refuses a low motherboard duty.
    fn apply_low(&mut self, _index: usize, _duty: u32) -> Result<()> {
        Err("Unsupported low-speed control".into())
    }
    fn accepts(&self, _cmd: &str) -> bool {
        true
    }
    fn standby(&self, _index: usize) -> bool {
        false
    }
    // The hardware process owns both numbers. Neither is a UI setting.
    fn cpu_trip(&self) -> u8 {
        rflow::FALLBACK
    }
    // Once per batch, only when at least one board group uses CPU + GPU.
    fn gpu_temperatures(&mut self, out: &mut GpuTemps) {
        out.record(None)
    }
    fn nvidia(&self, _index: usize) -> Option<Nvidia> {
        None
    }
    fn minimum(&self, index: usize) -> u32 {
        self.nvidia(index).map_or(40, |n| u32::from(n.minimum))
    }
    // Implementations may supply corroboration for a speed plateau only
    // after checking a separate protected tachometer on this very sample.
    fn paired_fan(&self, _index: usize) -> bool {
        false
    }
    // Only verified graphics-driver outputs bypass the motherboard pump heuristic.
    fn graphics_fan(&self, _index: usize) -> bool {
        false
    }
    fn writable(&self, index: usize) -> Result<()>;
    fn describe(&self) -> String;
    fn select(&self, index: usize, gaming: bool) -> Result<()>;
    // Mandatory CPU (board) or driver (graphics) temperature and the selected RPM.
    fn sample(&mut self, index: usize) -> Result<(u32, u32)>;
    fn apply(&mut self, index: usize, duty: u32) -> Result<()>;
    fn restore(&mut self, index: usize) -> Result<()>;

    #[cfg(test)]
    fn serve(
        &mut self,
        open: &str,
        read: impl FnMut() -> Result<Option<String>>,
        send: impl FnMut(String) -> Result<()>,
    ) -> Result<()> {
        self.checked(Screen::new(|| None, Duration::ZERO), open, read, send)
    }

    fn checked(
        &mut self,
        mut screen: Screen,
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
        let mut board_sources = [None; MAX_FANS];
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
            if self.graphics_fan(index) {
                if gaming {
                    return Err("GPU fans require their own temperature.".into());
                }
            } else if board_sources[group]
                .replace(gaming)
                .is_some_and(|s| s != gaming)
            {
                return Err("Inconsistent temperature sources for one curve.".into());
            }
            let role = if self.graphics_fan(index) {
                None
            } else {
                self.role(index)
            };
            let limit = role.and_then(|r| self.saved_limit(index).filter(|l| l.valid(r)));
            channels.push(Channel {
                index,
                group,
                gaming,
                healthy: 0,
                pattern: Pattern::default(),
                passive_since: None,
                hot: false,
                trip: if self.graphics_fan(index) {
                    rflow::FALLBACK
                } else {
                    self.cpu_trip()
                },
                gpu: 0,
                temperature: 0,
                rpm: 0,
                duty: 0,
                started: false,
                nvidia: self.nvidia(index),
                driver_auto: false,
                role,
                recheck: limit.map(|_| Default::default()),
                cal: Feedback {
                    limit,
                    ..Default::default()
                },
            });
        }
        if channels.is_empty() {
            return Err("Select a fan".into());
        }
        let motherboard = channels.iter().any(|c| !self.graphics_fan(c.index));
        let use_gpu = channels.iter().any(|c| c.gaming);
        let mut gpu = GpuTemps::default();
        let mut active = false;
        let mut calibration = calibration::Run::default();
        let mut last = Stamp::now()?;
        let result: Result<()> = (|| {
            while let Some(cmd) = read()? {
                if cmd == "STOP" {
                    break;
                }
                let received = Stamp::now()?;
                if received.expired_since(last, TIMEOUT) {
                    return Err(HEARTBEAT.into());
                }
                last = received;
                let mut fields = cmd.split_whitespace();
                let mut mask = 0u8;
                let setting = match fields.next() {
                    Some("SET") => true,
                    Some("CAL") if active => {
                        mask = fields
                            .next()
                            .and_then(|s| s.parse().ok())
                            .filter(|m| *m != 0)
                            .ok_or("Missing calibration selection")?;
                        true
                    }
                    Some("READ") if !active => false,
                    _ => return Err("Invalid control request".into()),
                };
                if motherboard {
                    // Latch USB changes even during a long read-only preview.
                    let result = screen.check(setting && !active || calibration.starting(mask));
                    if setting {
                        result?;
                    }
                }
                // Sample and validate the whole batch before the first write.
                let mut gpu_status = GpuStatus::Ready;
                if use_gpu {
                    gpu.begin();
                    self.gpu_temperatures(&mut gpu);
                    gpu_status = gpu.status();
                    if !active && gpu_status != GpuStatus::Ready && setting {
                        return Err("GPU temperature missing. Control was not started.".into());
                    }
                }
                for c in &mut channels {
                    let (local, rpm) = self.sample(c.index)?;
                    if !(10000..=115000).contains(&local) || rpm > 30000 {
                        return Err("Invalid temperature or RPM".into());
                    }
                    c.gpu = if c.gaming { gpu.hottest } else { 0 };
                    let raw = local.max(c.gpu);
                    c.temperature = raw;
                    c.rpm = rpm;
                    let spinning = (150..=10000).contains(&rpm);
                    let board = !self.graphics_fan(c.index);
                    // Never feed our own ramp back into the passive classifier.
                    // Keep the hard overspeed veto even after takeover.
                    let suspect = board
                        && (if c.started {
                            rpm >= FAST_TACH
                        } else {
                            c.pattern.observe(rpm);
                            c.pattern.blocked(self.paired_fan(c.index))
                        });
                    if !setting {
                        let ready = spinning && (!c.gaming || gpu_status == GpuStatus::Ready);
                        if !ready {
                            c.passive_since = None;
                        } else {
                            c.passive_since.get_or_insert_with(Instant::now);
                        }
                        c.healthy = if ready {
                            c.healthy.saturating_add(1)
                        } else {
                            0
                        };
                        continue;
                    }
                    if suspect {
                        return Err(FAST_WARNING.into());
                    }
                    self.writable(c.index)?;
                    if let (Some(check), Some(l)) = (&mut c.recheck, c.cal.limit)
                        && check.ready(Instant::now(), c.duty, rpm, l.reference)
                    {
                        c.recheck = None;
                    }
                    if board
                        && !c.started
                        && (usize::from(c.healthy) < READS
                            || c.passive_since.is_none_or(|t| t.elapsed() < screen.span))
                    {
                        return Err("Still checking for a pump. Monitoring only.".into());
                    }
                    let minimum = c.nvidia.map_or_else(
                        || c.cal.limit.map_or(40, |l| u32::from(l.minimum())),
                        |n| u32::from(n.minimum),
                    );
                    let n = fields
                        .next()
                        .and_then(|f| f.parse::<u32>().ok())
                        .filter(|v| (minimum..=100).contains(v))
                        .ok_or("Invalid duty")?;
                    c.hot = c.gaming && gpu_status == GpuStatus::HotMissing
                        || rflow::emergency(c.hot, rflow::margin(raw, c.trip, c.gpu));
                    // This is a latched handoff, distinct from startup standby.
                    // Keep checking policy, temperature and RPM on every tick.
                    if c.driver_auto {
                        if rpm != 0 && !spinning {
                            return Err("Invalid NVIDIA fan speed.".into());
                        }
                        continue;
                    }
                    // Only a previously approved zero-RPM GPU may wait for spin-up.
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
                    if !spinning && !c.unexpected_stop() {
                        return Err(format!(
                            "Fan stalled or invalid speed on output {} ({rpm} RPM).",
                            c.index
                        ));
                    }
                    if c.healthy < 3 {
                        return Err("Fan has too few healthy readings.".into());
                    }
                    // A missing optional input only changes the temperature
                    // fed to the curve. Preserve its smoothing and ramp limits.
                    c.duty = if !c.started || c.hot {
                        100
                    } else {
                        n.max(
                            c.cal
                                .limit
                                .map_or_else(|| self.minimum(c.index), |l| u32::from(l.minimum())),
                        )
                    };
                }
                if fields.next().is_some() {
                    return Err("Unexpected command data".into());
                }
                if setting {
                    if channels.iter().any(Channel::unexpected_stop) {
                        recheck_nvidia(self, &mut channels, received)?;
                    }
                    let probe =
                        calibration.update(&mut channels, mask, gpu_status, Instant::now())?;
                    // Propagate emergency floors from the newest raw samples
                    // to the entire group, even between two dashboard ticks.
                    let mut demand = [0; MAX_FANS];
                    for c in &mut channels {
                        if let Some(role) = c.role {
                            // Latch a loss of stability. Oscillating between a low
                            // target and the fallback would create repeated bursts.
                            if matches!(
                                c.cal.stage,
                                calibration::Stage::Idle | calibration::Stage::Done
                            ) && c.cal.limit.is_some_and(|l| {
                                c.recheck
                                    .as_ref()
                                    .is_some_and(|r| r.expired(Instant::now()))
                                    || c.recheck.is_none() && !l.usable(role, c.rpm)
                            }) {
                                c.cal.limit = None;
                                c.recheck = None;
                                c.cal.stage = calibration::Stage::Revoked;
                            }
                            let floor = c
                                .cal
                                .limit
                                .filter(|l| c.recheck.is_none() && l.usable(role, c.rpm))
                                .map_or_else(|| self.minimum(c.index), |l| u32::from(l.minimum()));
                            c.duty = c.duty.max(floor);
                        }
                        // A hot idle GPU can still need help from its
                        // active group members. Leave the idle fan alone.
                        demand[c.group] = demand[c.group].max(if c.hot { 100 } else { c.duty });
                    }
                    for (i, c) in channels.iter_mut().enumerate() {
                        if c.duty == 0 {
                            continue;
                        }
                        c.duty = demand[c.group];
                        if let Some((target, duty)) = probe
                            && target == i
                        {
                            c.duty = duty;
                        }
                        if Stamp::now()?.expired_since(received, MAX_BATCH) {
                            return Err(STALE_BATCH.into());
                        }
                        active = true;
                        // A failed driver call may still change the mode.
                        c.started = true;
                        if c.role.is_some()
                            && (c.duty < self.minimum(c.index)
                                || c.cal.stage == calibration::Stage::Testing)
                        {
                            self.apply_low(c.index, c.duty)?;
                        } else {
                            self.apply(c.index, c.duty)?;
                        }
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
                    if c.trip != rflow::FALLBACK {
                        let _ = write!(reply, " {} {}", c.trip, c.gpu);
                    }
                    if c.driver_auto {
                        reply.push_str(" NVIDIA_AUTO");
                    }
                    if c.gaming {
                        reply.push_str(match gpu_status {
                            GpuStatus::Ready => "",
                            GpuStatus::CpuOnly => " GPU_WAIT",
                            GpuStatus::Partial => " GPU_PARTIAL",
                            GpuStatus::HotMissing => " GPU_HOT",
                        });
                    }
                    c.cal.suffix(&mut reply);
                }
                send(reply)?;
            }
            Ok(())
        })();
        // Even a partially applied batch must unwind every output. A failed
        // restore must never prevent attempts on the remaining independent fans.
        let mut failure = None;
        for c in channels.iter().rev().filter(|c| c.started) {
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
        let screen = crate::usb::screen();
        writeln!(io::stdout(), "{}", screen.describe(hw.describe())).map_err(|e| e.to_string())?;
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
            Err(_) => Err(HEARTBEAT.into()),
        };
        let Some(open) = receive(Duration::from_secs(120))? else {
            return Ok(());
        };
        hw.checked(
            screen,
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
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Bench {
        calibrated: bool,
        board: u32,
        paired: bool,
        after: Option<u32>,
        slow_sample: bool,
        actions: Vec<(usize, u32)>,
    }
    #[test]
    fn gaps_use_only_live_temperatures_and_preserve_per_sensor_heat_alarms() {
        use GpuStatus::*;
        let mut g = GpuTemps::default();
        let mut sample = |values: &[Option<u32>]| {
            g.begin();
            for &t in values {
                g.record(t);
            }
            (g.status(), g.hottest)
        };
        assert_eq!(sample(&[Some(82000), Some(53000)]), (Ready, 82000));
        assert_eq!(sample(&[None, Some(54000)]), (Partial, 54000));
        for _ in 0..500 {
            assert_eq!(sample(&[None, Some(0)]), (CpuOnly, 0));
        }
        assert_eq!(sample(&[Some(u32::MAX), Some(9000)]), (CpuOnly, 0));
        assert_eq!(sample(&[Some(83000), Some(65000)]), (Ready, 83000));
        assert_eq!(sample(&[None, Some(62000)]), (HotMissing, 62000));
        assert_eq!(sample(&[Some(81000), None]), (Partial, 81000));
        assert_eq!(sample(&[None, None]), (HotMissing, 0));
        // Recovery of the actual hot adapter clears its alarm even if a
        // different adapter remains unavailable.
        assert_eq!(sample(&[Some(78000), None]), (Partial, 78000));
        assert_eq!(sample(&[None, None]), (CpuOnly, 0));
        assert_eq!(sample(&[Some(62000), Some(67000)]), (Ready, 67000));
    }

    const LOCK: &str = "USB pump detected";
    impl Hardware for Bench {
        fn role(&self, i: usize) -> Option<Role> {
            (i == 0 && self.calibrated).then_some(Role::Cpu)
        }
        fn saved_limit(&self, i: usize) -> Option<Limit> {
            self.role(i).map(|_| Limit {
                tested: 25,
                rpm: 510,
                reference: 850,
            })
        }
        fn paired_fan(&self, i: usize) -> bool {
            i == 0 && self.paired
        }
        fn select(&self, i: usize, _: bool) -> Result<()> {
            assert!(i < 2);
            Ok(())
        }
        fn writable(&self, _: usize) -> Result<()> {
            Ok(())
        }
        fn graphics_fan(&self, i: usize) -> bool {
            i == 1
        }
        fn describe(&self) -> String {
            "T\tProcessor\tGPU\nF\t0\tCPU_FAN\t900\t-\nG\t1\tGPU\t3050\t-\nREADY".into()
        }
        fn sample(&mut self, i: usize) -> Result<(u32, u32)> {
            if self.slow_sample && !self.actions.is_empty() {
                self.slow_sample = false;
                std::thread::sleep(MAX_BATCH + Duration::from_millis(50));
            }
            Ok((49000, if i == 0 { self.board } else { 3050 }))
        }
        fn apply(&mut self, i: usize, v: u32) -> Result<()> {
            self.actions.push((i, v));
            if i == 0
                && let Some(n) = self.after
            {
                self.board = n;
            }
            Ok(())
        }
        fn restore(&mut self, i: usize) -> Result<()> {
            self.actions.push((i, 0));
            Ok(())
        }
    }
    fn bench(board: u32) -> Bench {
        Bench {
            board,
            ..Default::default()
        }
    }
    #[test]
    fn saved_floor_never_skips_the_reference_check() {
        let mut hw = bench(850);
        hw.calibrated = true;
        let mut input =
            std::iter::repeat_n("READ", READS).chain(["SET 30", "SET 30", "SET 30", "STOP"]);
        hw.serve(
            "OPEN 0 0",
            || Ok(input.next().map(String::from)),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(hw.actions, [(0, 100), (0, 40), (0, 40), (0, 0)]);
    }
    #[test]
    fn late_requests_and_slow_sensor_batches_restore_before_the_next_write() {
        for reason in [HEARTBEAT, STALE_BATCH] {
            let mut hw = bench(900);
            hw.slow_sample = reason == STALE_BATCH;
            let mut n = 0;
            let result = hw.serve(
                "OPEN 1 0 0 0",
                || {
                    n += 1;
                    if n == READS + 2 && reason == HEARTBEAT {
                        std::thread::sleep(TIMEOUT + Duration::from_millis(50));
                    }
                    Ok(match n {
                        ..=READS => Some("READ".into()),
                        _ if n <= READS + 2 => Some("SET 50 50".into()),
                        _ => None,
                    })
                },
                |_| Ok(()),
            );
            assert_eq!(result.unwrap_err(), format!("RESTORED {reason}"));
            assert_eq!(hw.actions, [(1, 100), (0, 100), (0, 0), (1, 0)]);
        }
    }
    fn batch(hw: &mut Bench, screen: Screen) -> Result<()> {
        let mut cmds = ["READ"; READS].into_iter().chain(["SET 50 50", "STOP"]);
        hw.checked(
            screen,
            "OPEN 1:0 0 0:0 0",
            || Ok(cmds.next().map(String::from)),
            |_| Ok(()),
        )
    }
    #[test]
    fn usb_veto_in_worker_blocks_whole_batch_even_if_command_ignores_picker() {
        let mut hw = bench(900);
        let lock = Screen::new(|| Some(LOCK), Duration::ZERO);
        let lines = lock.describe(hw.describe());
        assert!(lines.contains(&format!("900\t{LOCK}")));
        assert!(lines.contains("3050\t-"));
        assert_eq!(batch(&mut hw, lock).unwrap_err(), LOCK);
        assert!(hw.actions.is_empty());
        // A board lock must not prevent a driver-only GPU connection.
        let mut cmds = ["READ", "READ", "READ", "SET 50", "STOP"].into_iter();
        hw.checked(
            Screen::new(|| Some(LOCK), Duration::ZERO),
            "OPEN 1 0",
            || Ok(cmds.next().map(String::from)),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(hw.actions, [(1, 100), (1, 0)]);
    }
    #[test]
    fn confirmed_pair_only_resolves_a_bounded_speed_plateau() {
        for rpm in [1709, 2090, 2150, 2151, 2400, 3111] {
            let mut hw = bench(rpm);
            hw.paired = true;
            assert_eq!(
                batch(&mut hw, Screen::new(|| Some(LOCK), Duration::ZERO)).unwrap_err(),
                LOCK
            );
            assert!(hw.actions.is_empty());
            let result = batch(&mut hw, Screen::new(|| None, Duration::ZERO));
            if rpm <= 2150 {
                result.unwrap();
                assert!(hw.actions.contains(&(0, 100)));
            } else {
                assert_eq!(result.unwrap_err(), FAST_WARNING);
                assert!(hw.actions.is_empty());
            }
        }
    }
    #[test]
    fn rechecks_before_first_write_and_latches_across_disconnect() {
        let mut hw = bench(900);
        let mut screen = Screen::new(|| None, Duration::ZERO);
        screen.probe = || Some(LOCK);
        assert_eq!(batch(&mut hw, screen).unwrap_err(), LOCK);
        let mut screen = Screen::new(|| Some(LOCK), Duration::ZERO);
        screen.probe = || None;
        assert_eq!(batch(&mut hw, screen).unwrap_err(), LOCK);
        assert!(hw.actions.is_empty());
    }
    #[test]
    fn preflight_rejects_spammed_reads_and_stable_mid_speed_before_touching_gpu() {
        let mut hw = bench(900);
        let err = batch(&mut hw, Screen::new(|| None, Duration::from_secs(3))).unwrap_err();
        assert!(err.contains("checking"));
        for rpm in [1200, 1680, 1900, 2800] {
            hw.board = rpm;
            assert_eq!(
                batch(&mut hw, Screen::new(|| None, Duration::ZERO)).unwrap_err(),
                FAST_WARNING
            );
        }
        let mut cmds = ["READ", "READ", "READ", "SET 50"].into_iter();
        hw.board = 900;
        assert!(
            hw.serve("OPEN 0 0", || Ok(cmds.next().map(String::from)), |_| Ok(()))
                .is_err()
        );
        assert!(hw.actions.is_empty());
    }
    #[test]
    fn high_speed_during_control_restores_all_touched_outputs() {
        let mut hw = bench(900);
        hw.after = Some(2600);
        let mut cmds = ["READ"; READS]
            .into_iter()
            .chain(["SET 50 50", "SET 50 50", "STOP"]);
        let e = hw
            .serve(
                "OPEN 1 0 0 0",
                || Ok(cmds.next().map(String::from)),
                |_| Ok(()),
            )
            .unwrap_err();
        assert!(e.starts_with("RESTORED "));
        assert_eq!(hw.actions, [(1, 100), (0, 100), (0, 0), (1, 0)]);
    }
}
