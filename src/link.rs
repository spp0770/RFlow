//! A scan and its session share a single child, so indexes cannot be reused after a rescan.
use crate::worker::calibration::{Feedback, LOWEST_TEST, Role, Stage};
use crate::{groups::Sources, worker::GpuStatus};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

pub const SAMPLE_TIMEOUT: &str = "Hardware sample timed out";

pub fn legacy() -> bool {
    cfg!(windows) && std::env::args_os().nth(1).is_some_and(|s| s == "--legacy")
}
pub fn adapter() -> PathBuf {
    let path = std::env::current_exe().unwrap();
    #[cfg(windows)]
    if legacy() {
        return path.with_file_name("hardware").join("RFlow.Adapter.exe");
    }
    path
}

#[derive(Debug, Clone)]
pub struct Fan {
    pub gpu: bool,
    pub nv_min: Option<u8>,
    #[cfg(windows)]
    pub key: Option<String>,
    pub name: String,
    pub rpm: u32,
    pub reason: String,
}
impl Fan {
    pub fn from_row(row: &[&str], expected: usize) -> Result<Self, String> {
        let [kind @ ("F" | "G"), id, name, rpm, reason, tail @ ..] = row else {
            return Err("Invalid fan row".into());
        };
        let (nv_min, tail) = if *kind == "G"
            && let Some(n) = tail.first().and_then(|v| v.strip_prefix("NVML:"))
        {
            let min = n
                .parse::<u8>()
                .ok()
                .filter(|n| (rflow::NVIDIA_MIN_DUTY..=rflow::MIN_DUTY).contains(n))
                .ok_or("Invalid NVIDIA minimum")?;
            (Some(min), &tail[1..])
        } else {
            (None, tail)
        };
        if expected >= 512
            || id.parse() != Ok(expected)
            || name.is_empty()
            || !(tail.is_empty() || *kind == "G" && tail.len() == 1)
        {
            return Err("Invalid fan identity".into());
        }
        Ok(Self {
            gpu: *kind == "G",
            nv_min,
            name: name.to_string(),
            rpm: rpm.parse().map_err(|_| "Invalid RPM")?,
            reason: reason.to_string(),
            #[cfg(windows)]
            key: tail.first().map(|k| k.to_string()),
        })
    }
    pub fn writable(&self) -> bool {
        self.reason == "-"
    }
    pub fn minimum(&self) -> u8 {
        self.nv_min.unwrap_or(rflow::MIN_DUTY)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Sample {
    pub cal: Feedback,
    pub raw: f32,
    pub rpm: u32,
    pub applied: u8,
    pub driver_auto: bool,
    pub trip: u8,
    pub gpu: u32,
    pub gpu_status: GpuStatus,
}
impl Sample {
    pub fn margin(&self) -> i32 {
        if self.gpu_status == GpuStatus::HotMissing {
            // Ramp back down through the regular controller after recovery.
            return 0;
        }
        rflow::margin((self.raw * 1000.).round() as u32, self.trip, self.gpu)
    }
}

#[cfg(test)]
fn parse(line: &str) -> Result<Sample, String> {
    parse_for(line, None)
}

#[cfg(test)]
fn parse_for(line: &str, nv_min: Option<u8>) -> Result<Sample, String> {
    parse_target(line, nv_min, None, false)
}

fn parse_target(
    line: &str,
    nv_min: Option<u8>,
    role: Option<Role>,
    testing: bool,
) -> Result<Sample, String> {
    if let Some(reason) = line.strip_prefix("ERROR ") {
        return Err(reason.to_owned());
    }
    let (line, cal) = Feedback::parse(line, role)?;
    if !matches!(cal.stage, Stage::Idle | Stage::Revoked) && !testing
        || nv_min.is_some() && cal != Feedback::default()
    {
        return Err("Unexpected calibration state".into());
    }
    let min = if cal.stage == Stage::Testing {
        LOWEST_TEST
    } else {
        cal.limit
            .map_or(nv_min.unwrap_or(rflow::MIN_DUTY), |l| l.minimum())
    };
    let driver_auto = line.ends_with(" NVIDIA_AUTO");
    let (line, gpu_status) = if let Some(s) = line.strip_suffix(" NVIDIA_AUTO") {
        (s, GpuStatus::Ready)
    } else if let Some(s) = line.strip_suffix(" GPU_WAIT") {
        (s, GpuStatus::CpuOnly)
    } else if let Some(s) = line.strip_suffix(" GPU_PARTIAL") {
        (s, GpuStatus::Partial)
    } else if let Some(s) = line.strip_suffix(" GPU_HOT") {
        (s, GpuStatus::HotMissing)
    } else {
        (line, GpuStatus::Ready)
    };
    let mut fields = line.split_whitespace();
    let raw = fields
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(f32::NAN);
    let rpm = fields
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(u32::MAX);
    let applied = fields.next().and_then(|v| v.parse().ok()).unwrap_or(255);
    let (trip, gpu) = match fields.next() {
        None => (rflow::FALLBACK, 0),
        Some(t) => {
            let trip = t
                .parse::<u8>()
                .ok()
                .filter(|n| (87..=rflow::MAX_TRIP).contains(n))
                .ok_or("Invalid thermal limit")?;
            let gpu = fields
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .filter(|&n| n == 0 || (10000..=(raw * 1000.).round() as u32).contains(&n))
                .ok_or("Invalid GPU reading")?;
            (trip, gpu)
        }
    };
    if line.starts_with("S ")
        && (10.0..=115.0).contains(&raw)
        && rpm <= 30000
        && (gpu_status != GpuStatus::HotMissing || matches!(applied, 0 | 100))
        && (gpu_status != GpuStatus::CpuOnly || gpu == 0)
        && (!driver_auto
            || nv_min.is_some() && applied == 0 && (rpm == 0 || (150..=10000).contains(&rpm)))
        && (nv_min.is_none()
            || trip == rflow::FALLBACK && gpu == 0 && gpu_status == GpuStatus::Ready)
        && (applied == 0 || ((min..=100).contains(&applied) && (150..=10000).contains(&rpm)))
        && fields.next().is_none()
    {
        Ok(Sample {
            cal,
            raw,
            rpm,
            applied,
            driver_auto,
            trip,
            gpu,
            gpu_status,
        })
    } else {
        Err("Invalid sensor response".into())
    }
}

struct Pipe {
    input: ChildStdin,
    output: Receiver<String>,
}
impl Pipe {
    fn send(&mut self, line: &str) -> Result<(), String> {
        writeln!(self.input, "{line}").map_err(|e| e.to_string())
    }
    fn receive(&self) -> Result<Option<String>, String> {
        match self.output.try_recv() {
            Ok(line) => match line.strip_prefix("ERROR ") {
                Some(e) => Err(e.to_owned()),
                None => Ok(Some(line)),
            },
            Err(TryRecvError::Empty) => Ok(None),
            Err(_) => {
                Err("Hardware adapter disconnected. Check its version and permissions.".into())
            }
        }
    }
}

pub struct Scan {
    pipe: Pipe,
    started: Instant,
    pub ready: bool,
    pub cpu: String,
    pub gpu: String,
    pub fans: Vec<Fan>,
}
impl Scan {
    pub fn spawn(path: PathBuf) -> Result<Self, String> {
        Self::start(path, "--discover")
    }
    #[cfg(windows)]
    pub fn approved() -> Result<Self, String> {
        Self::start(
            std::env::current_exe().map_err(|e| e.to_string())?,
            "--discover-startup",
        )
    }
    #[cfg(windows)]
    pub fn cpu_only() -> Result<Self, String> {
        Self::start(
            std::env::current_exe().map_err(|e| e.to_string())?,
            "--discover-cpu",
        )
    }
    #[cfg(test)]
    pub(crate) fn fixture(mode: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target/debug/examples")
            .join(format!("mock{}", std::env::consts::EXE_SUFFIX));
        Self::start(path, mode).unwrap()
    }
    fn start(path: PathBuf, mode: &str) -> Result<Self, String> {
        let mut cmd = Command::new(&path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            // Keep the worker alive to restore the previous mode if the UI gets Ctrl+C.
            cmd.process_group(0);
        }
        let mut child = cmd
            .current_dir(path.parent().unwrap())
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = child.stdin.take().unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, output) = mpsc::sync_channel(128);
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
            // Reap the adapter even if the user closed the selection dialog.
            let _ = child.wait();
        });
        Ok(Self {
            pipe: Pipe { input, output },
            started: Instant::now(),
            ready: false,
            cpu: String::new(),
            gpu: String::new(),
            fans: vec![],
        })
    }
    pub fn poll(&mut self) -> Result<(), String> {
        let limit = if self.ready { 110. } else { 20. };
        if self.started.elapsed().as_secs_f32() > limit {
            return Err("Scan expired. Reconnect to refresh devices.".into());
        }
        while let Some(line) = self.pipe.receive()? {
            let f: Vec<_> = line.split('\t').collect();
            match f.as_slice() {
                ["T", cpu, gpu] if !self.ready && self.cpu.is_empty() && !cpu.is_empty() => {
                    self.cpu = cpu.to_string();
                    self.gpu = gpu.to_string();
                }
                ["F" | "G", ..] if !self.ready => {
                    let mut fan = Fan::from_row(&f, self.fans.len())?;
                    if legacy() {
                        fan.reason = "Legacy adapter. Monitoring only.".into();
                    }
                    self.fans.push(fan);
                }
                ["READY"] if !self.ready && !self.cpu.is_empty() && !self.fans.is_empty() => {
                    self.ready = true;
                }
                _ => {
                    return Err(
                        "Unexpected scan response. Update the adapter with this release.".into(),
                    );
                }
            }
        }
        Ok(())
    }
    pub fn has_gpu_temp(&self) -> bool {
        !self.gpu.is_empty() && self.gpu != "-"
    }
    #[cfg(windows)]
    pub fn open(self, index: usize) -> Result<Link, String> {
        self.open_many(&[(index, 0)], Sources::default())
    }
    pub fn open_many(
        mut self,
        selection: &[(usize, usize)],
        sources: Sources,
    ) -> Result<Link, String> {
        if !self.ready
            || selection.is_empty()
            || selection.len() > crate::worker::MAX_FANS
            || legacy() && selection.len() != 1
        {
            return Err("Select available fans.".into());
        }
        let mut cmd = String::from("OPEN");
        let mut targets = vec![];
        for (i, &(index, group)) in selection.iter().enumerate() {
            let fan = self.fans.get(index).ok_or("Unknown fan")?.clone();
            if group >= crate::worker::MAX_FANS
                || selection[..i].iter().any(|&(n, _)| n == index)
                || selection.len() > 1 && !fan.writable()
            {
                return Err("Select separate, controllable fans.".into());
            }
            let mix = !fan.gpu && sources.hotter(group);
            if mix && !self.has_gpu_temp() {
                return Err(
                    "Missing GPU temperature. Check the GPU or choose CPU for this curve.".into(),
                );
            }
            append_open(&mut cmd, selection.len(), index, group, mix);
            targets.push(Target {
                role: if fan.gpu || !fan.writable() {
                    None
                } else {
                    crate::identify::role(&fan.name)
                },
                fan,
                group,
                pattern: Default::default(),
                speed_hold: false,
                sample: Sample::default(),
                waiting: false,
            });
        }
        self.pipe.send(&cmd)?;
        self.pipe.send("READ")?;
        Ok(Link {
            #[cfg(windows)]
            protected_pump: crate::startup::pump_ok(&self.fans),
            pipe: Some(self.pipe),
            targets,
            calibrate: 0,
            automatic: false,
            guided: false,
            sources,
            imported: false,
            sent: Instant::now(),
            reads: 0,
            healthy: 0,
            armed: false,
            expecting_write: false,
            restored: false,
        })
    }
}

pub fn append_open(cmd: &mut String, count: usize, index: usize, group: usize, mix: bool) {
    if count == 1 {
        cmd.push_str(&format!(" {index} {}", u8::from(mix)));
    } else {
        cmd.push_str(&format!(" {index}:{group} {}", u8::from(mix)));
    }
}

#[derive(Clone)]
pub struct Target {
    pub role: Option<Role>,
    pub(crate) pattern: crate::worker::Pattern,
    pub(crate) speed_hold: bool,
    pub waiting: bool,
    pub fan: Fan,
    pub group: usize,
    pub sample: Sample,
}
impl Target {
    pub fn minimum(&self) -> u8 {
        self.sample
            .cal
            .limit
            .map_or_else(|| self.fan.minimum(), |l| l.minimum())
    }
    #[cfg(windows)]
    pub fn verified_duty(&self, default: u8) -> bool {
        let min = if self.sample.cal.stage == Stage::Testing {
            LOWEST_TEST
        } else {
            self.sample.cal.limit.map_or(default, |l| l.minimum())
        };
        self.sample.applied >= min
    }
}
pub struct Link {
    pub calibrate: u8,
    #[cfg(windows)]
    pub protected_pump: bool,
    pipe: Option<Pipe>,
    pub targets: Vec<Target>,
    pub automatic: bool,
    pub guided: bool,
    pub sources: Sources,
    pub imported: bool,
    sent: Instant,
    pub reads: usize,
    healthy: u8,
    pub armed: bool,
    expecting_write: bool,
    restored: bool,
}
impl Link {
    pub fn group_minimum(&self, slot: usize) -> u8 {
        self.targets
            .iter()
            .filter(|t| t.group == slot)
            .map(Target::minimum)
            .max()
            .unwrap_or(rflow::MIN_DUTY)
    }
    pub fn handed_off(&self) -> bool {
        self.targets.iter().any(|t| t.sample.driver_auto)
    }
    // The dashboard retains a read-only projection of the selected fans.
    // Only the control thread owns the live connection after handoff.
    pub fn detach(&mut self) -> Self {
        Self {
            #[cfg(windows)]
            protected_pump: self.protected_pump,
            pipe: self.pipe.take(),
            targets: self.targets.clone(),
            calibrate: self.calibrate,
            automatic: self.automatic,
            guided: self.guided,
            sources: self.sources,
            imported: self.imported,
            sent: self.sent,
            reads: self.reads,
            healthy: self.healthy,
            armed: self.armed,
            expecting_write: self.expecting_write,
            restored: self.restored,
        }
    }
    fn direct(&mut self) -> Result<&mut Pipe, String> {
        self.pipe
            .as_mut()
            .ok_or_else(|| "Fan control has moved to the background.".into())
    }
    pub fn acknowledged(&self) -> bool {
        self.armed
            && self.expecting_write
            && self
                .targets
                .iter()
                .all(|t| t.sample.applied > 0 || t.waiting || t.sample.driver_auto)
    }
    // Setup can spend minutes reading this link without ever ticking a
    // controller. The first handoff still has to pass poll's reply timeout.
    pub fn first_controller_tick(&self) -> bool {
        self.reads == 1 || self.guided && self.armed && !self.expecting_write
    }
    pub fn grouped(&self) -> bool {
        self.automatic
            || self.guided
            || self.imported
            || self.targets.len() > 1
            || self.targets[0].fan.gpu
    }
    pub fn writable(&self) -> bool {
        self.targets.iter().all(|t| t.fan.writable())
    }
    pub fn speed_hold(&self) -> bool {
        self.targets.iter().any(|t| t.speed_hold)
    }
    pub fn reason(&self) -> Option<&str> {
        self.targets
            .iter()
            .find(|t| !t.fan.writable())
            .map(|t| t.fan.reason.as_str())
    }
    pub fn gpu_status(&self) -> GpuStatus {
        self.targets
            .iter()
            .find_map(|t| (t.sample.gpu_status != GpuStatus::Ready).then_some(t.sample.gpu_status))
            .unwrap_or_default()
    }
    pub fn source(&self, slot: usize) -> &'static str {
        let gpu = self.targets.iter().any(|t| t.group == slot && t.fan.gpu);
        if let Some(t) = self
            .targets
            .iter()
            .find(|t| t.group == slot && t.sample.gpu_status != GpuStatus::Ready)
        {
            return if !gpu && t.sample.gpu_status == GpuStatus::CpuOnly {
                "CPU temperature"
            } else {
                "Available sensors"
            };
        }
        let board = self.targets.iter().any(|t| t.group == slot && !t.fan.gpu);
        if board && (gpu || self.sources.hotter(slot)) {
            "Hotter of CPU / GPU"
        } else if gpu {
            "GPU temperature"
        } else {
            "CPU temperature"
        }
    }
    #[cfg(all(test, windows))]
    pub(crate) fn spawn(header: usize, path: PathBuf) -> Result<Self, String> {
        let mut scan = Scan::spawn(path)?;
        while !scan.ready {
            scan.poll()?;
            std::thread::sleep(Duration::from_millis(10));
        }
        scan.open(header)
    }
    fn ready(&self) -> bool {
        let minimum = if self.targets.iter().all(|t| t.fan.gpu) {
            3
        } else {
            crate::worker::READS
        };
        usize::from(self.healthy) >= minimum && !self.speed_hold()
    }
    pub fn can_arm(&self) -> bool {
        !self.armed
            && self.targets.iter().all(|t| t.fan.writable())
            && self.ready()
            && self.sent.elapsed().as_secs_f32() < 2.
    }
    pub fn poll(&mut self) -> Result<Option<Sample>, String> {
        let received = self.direct()?.receive().map_err(|e| {
            if let Some(reason) = e.strip_prefix("RESTORED ") {
                self.restored = true;
                reason.to_owned()
            } else {
                e
            }
        })?;
        // Prefer the worker's actual failure and restore acknowledgement
        // over a generic UI timeout, but never accept stale sample data.
        if self.sent.elapsed().as_secs_f32() > 2. {
            return Err(SAMPLE_TIMEOUT.into());
        }
        let Some(line) = received else {
            return Ok(None);
        };
        let mut fields = line.split('|');
        let mut spinning = true;
        for (i, t) in self.targets.iter_mut().enumerate() {
            let s = parse_target(
                fields.next().ok_or("Missing fan reading")?,
                t.fan.nv_min,
                t.role,
                self.calibrate & (1 << i) != 0,
            )?;
            if s.gpu_status != GpuStatus::Ready {
                if t.fan.gpu || !self.sources.hotter(t.group) {
                    return Err("Unexpected GPU sensor state".into());
                }
                // During preview a fresh set of healthy samples is mandatory.
                if s.applied == 0 {
                    spinning = false;
                }
            }
            if t.sample.driver_auto && !s.driver_auto
                || s.driver_auto && (!self.expecting_write || !t.fan.gpu)
            {
                return Err("Unexpected NVIDIA policy transition".into());
            }
            if s.applied > 0 || s.driver_auto {
                t.waiting = false
            }
            if (s.applied > 0 || s.driver_auto) != self.expecting_write
                && !(t.waiting && s.applied == 0)
            {
                return Err("Unexpected control state".into());
            }
            if s.applied == 0 && !t.fan.gpu {
                t.speed_hold = t.pattern.observe(s.rpm);
                if s.rpm >= crate::worker::FAST_TACH && t.fan.writable() {
                    t.fan.reason = crate::worker::FAST_WARNING.into();
                }
            }
            spinning &=
                (t.waiting || s.driver_auto) && s.rpm <= 10000 || (150..=10000).contains(&s.rpm);
            t.sample = s;
        }
        if fields.next().is_some() {
            return Err("Unexpected fan reading".into());
        }
        self.reads += 1;
        self.healthy = if spinning {
            self.healthy.saturating_add(1)
        } else {
            0
        };
        Ok(Some(self.targets[0].sample))
    }
    pub fn request(&mut self, duty: f32) -> Result<(), String> {
        self.request_batch(&[duty])
    }
    pub fn request_batch(&mut self, duties: &[f32]) -> Result<(), String> {
        if self.armed {
            if self.targets.len() != duties.len()
                || !self.ready()
                || self.targets.iter().any(|t| !t.fan.writable())
                || duties
                    .iter()
                    .zip(&self.targets)
                    .any(|(d, t)| !(f32::from(t.minimum())..=100.0).contains(d))
            {
                return Err("Unsafe control request".into());
            }
            use std::fmt::Write as _;
            let mut cmd = if self.calibrate == 0 {
                String::from("SET")
            } else {
                format!("CAL {}", self.calibrate)
            };
            for duty in duties {
                let _ = write!(cmd, " {duty:.0}");
            }
            self.direct()?.send(&cmd)?;
        } else {
            self.direct()?.send("READ")?;
        }
        self.expecting_write = self.armed;
        self.sent = Instant::now();
        Ok(())
    }
    #[cfg(all(test, windows))]
    pub fn stop(self) -> Result<(), String> {
        self.close(&mut None)
    }
    pub fn close(mut self, fault: &mut Option<String>) -> Result<(), String> {
        if self.restored {
            return Ok(());
        }
        let mut pipe = self
            .pipe
            .take()
            .ok_or("Hardware connection already handed off.")?;
        let _ = pipe.send("STOP");
        drop(pipe.input);
        if !self.armed {
            return Ok(());
        }
        let end = Instant::now() + Duration::from_secs(3);
        while let Ok(line) = pipe
            .output
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if line == "DONE" {
                return Ok(());
            }
            // STOP may race an outstanding SET. A late stall or pump veto
            // must never be hidden by a local timeout or a suspend request.
            if let Some(reason) = line.strip_prefix("ERROR RESTORED ") {
                *fault = Some(reason.to_owned());
                return Ok(());
            }
            if let Some(error) = line.strip_prefix("ERROR ") {
                return Err(error.to_string());
            }
            let mut fields = line.split('|');
            for (i, t) in self.targets.iter().enumerate() {
                parse_target(
                    fields.next().ok_or("Missing fan reading")?,
                    t.fan.nv_min,
                    t.role,
                    self.calibrate & (1 << i) != 0,
                )?;
            }
            if fields.next().is_some() {
                return Err("Unexpected fan reading".into());
            }
        }
        Err("Restore unverified. Check fan speed and reboot if necessary.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn fault_after_arming_reports_restore_once() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut link = Link::spawn(0, exe).unwrap();
        let wait = |link: &mut Link| -> Result<Sample, String> {
            loop {
                if let Some(s) = link.poll()? {
                    return Ok(s);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        for i in 0..crate::worker::READS {
            wait(&mut link).unwrap();
            if i + 1 == crate::worker::READS {
                link.armed = true
            }
            link.request(50.).unwrap();
        }
        assert_eq!(wait(&mut link).unwrap().applied, 100);
        link.direct().unwrap().send("READ").unwrap();
        let err = wait(&mut link).unwrap_err();
        assert_eq!(err, "Invalid control request");
        assert!(link.restored);
        assert!(link.stop().is_ok());
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn pipe_roundtrip() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut link = Link::spawn(0, exe).unwrap();
        for expected in [0; crate::worker::READS].into_iter().chain([100, 51]) {
            let sample = loop {
                if let Some(value) = link.poll().unwrap() {
                    break value;
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(sample.applied, expected);
            assert_eq!(sample.rpm, 900);
            if link.reads == crate::worker::READS {
                link.armed = true
            }
            if link.reads < crate::worker::READS + 2 {
                link.request(51.).unwrap();
            }
        }
        link.stop().unwrap();
    }

    #[test]
    fn fallback_and_recovery_follow_the_same_smoothed_curve() {
        let curve = rflow::Curve::preset(1);
        let mut controller = rflow::Controller::default();
        for (line, ticks, target) in [
            ("S 71 950 57 87 71000", 30, 71.),
            ("S 50 950 57 87 0 GPU_WAIT", 100, 50.),
            ("S 62 950 47 87 0 GPU_WAIT", 100, 62.),
            ("S 70 950 56 87 70000 GPU_PARTIAL", 100, 70.),
            ("S 75 950 68 87 75000", 100, 75.),
        ] {
            let input = parse(line).unwrap();
            for _ in 0..ticks {
                let previous = controller.reading.duty;
                let reading = controller
                    .tick_with_margin(&curve, input.raw, 0.75, input.margin())
                    .unwrap();
                assert!(!reading.guard && reading.duty < 100.);
                if previous > 0. {
                    let delta = reading.duty - previous;
                    assert!(delta <= f32::from(curve.response[2]) * 0.75 + 0.001);
                    assert!(-delta <= f32::from(curve.response[3]) * 0.75 + 0.001);
                }
            }
            assert!((controller.reading.duty - curve.duty_at(target)).abs() <= 1.01);
        }
    }

    #[test]
    fn nvml_readings_are_bound_to_the_discovered_driver_and_floor() {
        let f = Fan::from_row(
            &[
                "G",
                "0",
                "GPU",
                "950",
                "-",
                "NVML:34",
                "nv:GPU-0123456789abcdef:1",
            ],
            0,
        )
        .unwrap();
        assert_eq!(f.minimum(), 34);
        #[cfg(windows)]
        assert_eq!(f.key.as_deref(), Some("nv:GPU-0123456789abcdef:1"));
        assert!(parse_for("S 53 990 34", f.nv_min).is_ok());
        assert!(parse_for("S 53 990 33", f.nv_min).is_err());
        assert!(
            parse_for("S 53 0 0 NVIDIA_AUTO", f.nv_min)
                .unwrap()
                .driver_auto
        );
        for line in [
            "S 53 990 34 NVIDIA_AUTO",
            "S 53 149 0 NVIDIA_AUTO",
            "S 53 0 0 GPU_WAIT NVIDIA_AUTO",
            "S 53 0 0 90 0 NVIDIA_AUTO",
        ] {
            assert!(parse_for(line, f.nv_min).is_err());
        }
        assert!(parse("S 53 0 0 NVIDIA_AUTO").is_err());
        for kind in ["F", "G"] {
            for bad in ["NVML:29", "NVML:41", "NVML:", "NVML:x"] {
                assert!(Fan::from_row(&[kind, "0", "GPU", "950", "-", bad], 0).is_err());
            }
        }
    }

    #[test]
    fn rejects_bad_telemetry() {
        for line in [
            "S NaN 750 42",
            "S 51 0 42",
            "S 55 720 30",
            "S 72 990 0 junk",
            "S 83 970 50 99 0",
            "S 83 970 50 87 86000",
            "S 83 970 50 87",
            "S 83 970 50 87 0 extra",
            "S 53 790 42 GPU_HOT",
            "S 53 790 59 87 47000 GPU_WAIT",
            "S 53 790 100 GPU_HOT GPU_WAIT",
            "DONE",
            "ERROR Fault",
        ] {
            assert!(parse(line).is_err());
        }
        let partial = parse("S 63 790 59 87 63000 GPU_PARTIAL").unwrap();
        assert_eq!(partial.gpu_status, GpuStatus::Partial);
        assert_eq!(partial.margin(), 20000);
        let full = parse("S 53 790 100 87 0 GPU_HOT").unwrap();
        assert_eq!(full.gpu_status, GpuStatus::HotMissing);
        assert_eq!(full.margin(), 0);
        let gap = parse("S 53 790 59 GPU_WAIT").unwrap();
        assert_eq!(gap.gpu_status, GpuStatus::CpuOnly);
        assert_eq!(gap.margin(), 30000);
        assert_eq!(parse("S 83 970 50 87 0").unwrap().margin(), 4000);
        assert_eq!(parse("S 83 970 50 87 83000").unwrap().margin(), 0);
        assert_eq!(parse("S 83 970 50").unwrap().margin(), 0);
        assert_eq!(parse("S 53.5 1460 42").unwrap().applied, 42);
        assert_eq!(parse("S 53.5 1460 0").unwrap().rpm, 1460);
    }
}
