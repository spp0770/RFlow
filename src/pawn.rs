//! Native Windows worker. A scan owns its sensor handles for one interactive session.
mod cpu;
mod driver;
pub(crate) use driver::Driver;
pub const BUS_BUSY: &str = "Hardware bus busy. Close other hardware tools.";
mod fan;
mod gpu;
mod lpc;
mod nvidia;
mod radeon;
mod trace;
pub use trace::sensors;

use crate::worker::{self, Hardware, Result};
use cpu::Cpu;
use fan::{Channel, Output, Vendor};
use gpu::Gpu;
use lpc::Lpc;

pub fn list_gpus() {
    for gpu in Gpu::discover() {
        if let Ok((temp, rpm)) = gpu.sample() {
            let fan = if rpm == 0 {
                "no RPM reading".to_string()
            } else {
                format!("{rpm} RPM")
            };
            println!("{}  {:.1} C  {fan}", gpu.name, temp as f32 / 1000.);
            if let Some(soc) = gpu.radeon().and_then(|amd| amd.soc()) {
                println!("AMD SoC  {soc:.1} C");
            }
            if let Some(nv) = &gpu.nvidia {
                for (label, value) in ["Hot spot", "Memory junction"]
                    .into_iter()
                    .zip(nv.temperatures())
                {
                    if let Some(t) = value {
                        println!("{label}  {t:.1} C");
                    }
                }
                if let Some(busy) = nv.load() {
                    println!("GPU busy  {busy}%");
                }
                if let Some(readings) = nv.readings() {
                    for (n, id) in readings.ids().into_iter().enumerate() {
                        if let Some((rpm, _)) = readings.get(id) {
                            println!("Fan {}  {rpm} RPM", n + 1);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Source {
    Board(Channel),
    Auxiliary(Channel),
    Gpu(usize),
    Nvidia(usize, u32),
    None,
}
struct Fan {
    name: String,
    initial: u32,
    source: Source,
    control: Result<Output>,
}
struct Inventory {
    cpu: Option<Cpu>,
    gpus: Vec<Gpu>,
    io: Option<Lpc>,
    aux: Option<Lpc>,
    x870: bool,
    startup_pair: bool,
    limits: Vec<(String, worker::calibration::Limit)>,
    saved: crate::identify::SavedHeaders,
    trip: u8,
    fans: Vec<Fan>,
}

impl Inventory {
    fn discover() -> Result<Self> {
        let cpu = Cpu::open()?;
        cpu.read()?;
        Ok(Self::detect(Some(cpu), false))
    }
    // Monitoring can still use board and video sensors if the CPU is unsupported.
    fn detect(cpu: Option<Cpu>, telemetry_only: bool) -> Self {
        let vendor = Vendor::from_name(&crate::windows::board_vendor());
        let machine = crate::machine();
        let board = machine.board.to_ascii_uppercase();
        let trip = rflow::cpu_trip(match &cpu {
            Some(Cpu::Intel(_, _, limit)) => Some(*limit),
            Some(Cpu::Amd(..)) => rflow::ryzen_max(&machine.cpu),
            None => None,
        });
        let x870 = vendor == Vendor::Gigabyte
            && matches!(
                board.as_str(),
                "X870 AORUS ELITE WIFI7 ICE" | "X870 AORUS ELITE WIFI7"
            );
        let mut fans = vec![];
        let controller = Lpc::discover(vendor == Vendor::Gigabyte);
        let scan = match &controller {
            Ok(io) => io.transaction(|io| {
                let mut found = vec![];
                for index in 0..io.chip.count() {
                    let channel = Channel {
                        chip: io.chip,
                        index,
                    };
                    let header = channel.header(vendor, &board, io.slot);
                    // A temporarily unreadable tachometer must not hide the rest
                    // of a monitor. Control discovery still fails closed.
                    let rpm = if telemetry_only {
                        channel.rpm(io).unwrap_or_default()
                    } else {
                        channel.rpm(io)?
                    };
                    let display = header.or_else(|| channel.protected_name(x870));
                    if rpm == 0 && display.is_none() {
                        continue;
                    }
                    let label = display
                        .map(String::from)
                        .unwrap_or_else(|| format!("Fan {} (unmapped)", index + 1));
                    found.push(Fan {
                        name: format!("{} / {label}", io.chip.label()),
                        initial: rpm,
                        source: Source::Board(channel),
                        control: if telemetry_only {
                            Err("Sensor only".into())
                        } else {
                            cpu.as_ref()
                                .ok_or_else(|| "No CPU sensor".to_string())
                                .and_then(|cpu| channel.output(io, header, rpm, cpu.low_limit()))
                        },
                    });
                }
                Ok(found)
            }),
            Err(reason) => Err(reason.clone()),
        };
        match scan {
            Ok(list) if !list.is_empty() => fans = list,
            other => fans.push(Fan {
                name: "Temperatures only".into(),
                initial: 0,
                source: Source::None,
                control: Err(other
                    .err()
                    .unwrap_or_else(|| "No readable tachometers. Monitoring only.".into())),
            }),
        }
        let aux = if x870 {
            controller.as_ref().ok().and_then(|io| io.secondary().ok())
        } else {
            None
        };
        if let Some(io) = &aux {
            let extra = io.transaction(|io| {
                let mut found = vec![];
                for index in 0..io.chip.count() {
                    let channel = Channel {
                        chip: io.chip,
                        index,
                    };
                    let header = channel
                        .protected_name(x870)
                        .ok_or("Unknown auxiliary channel")?;
                    found.push(Fan {
                        name: format!("{} / {header}", io.chip.label()),
                        initial: if telemetry_only { 0 } else { channel.rpm(io)? },
                        source: Source::Auxiliary(channel),
                        control: Err("Secondary controller. Monitoring only.".into()),
                    });
                }
                Ok(found)
            });
            if let Ok(extra) = extra {
                fans.extend(extra);
            }
        }
        let gpus = Self::graphics(&mut fans);
        Self {
            cpu,
            gpus,
            io: controller.ok(),
            aux,
            x870,
            startup_pair: false,
            limits: Vec::new(),
            saved: Default::default(),
            trip,
            fans,
        }
    }
    fn graphics(fans: &mut Vec<Fan>) -> Vec<Gpu> {
        let gpus = Gpu::discover();
        for (i, gpu) in gpus.iter().enumerate() {
            if let Some(status) = gpu.nvidia.as_ref().and_then(|nv| nv.readings()) {
                let before = fans.len();
                for (n, id) in status.ids().into_iter().enumerate() {
                    if let Some((rpm, _)) = status.get(id) {
                        fans.push(Fan {
                            name: format!("{} / fan {}", gpu.name, n + 1),
                            initial: rpm,
                            source: Source::Nvidia(i, id),
                            control: Err("GPU fans are monitor only.".into()),
                        });
                    }
                }
                if fans.len() > before {
                    continue;
                }
            }
            if let Ok((_, rpm @ 1..)) = gpu.sample() {
                fans.push(Fan {
                    name: format!("{} / fan", gpu.name),
                    initial: rpm,
                    source: Source::Gpu(i),
                    control: Err("GPU fans are monitor only.".into()),
                });
            }
        }
        gpus
    }
}
impl Inventory {
    fn check_saved(&mut self, saved: crate::identify::SavedHeaders) {
        if self.x870
            && self
                .io
                .as_ref()
                .is_some_and(|io| io.chip == lpc::Chip::Ite(0x8696) && io.slot == 0)
            && self.fans.iter().any(|f| {
                f.name == crate::startup::FAN
                    && f.control.is_ok()
                    && (450..=2300).contains(&f.initial)
            })
            && self.fans.iter().any(|f| {
                f.name == "IT8696E / CPU_OPT"
                    && f.control.is_err()
                    && (2350..=3400).contains(&f.initial)
            })
        {
            self.saved = saved;
        }
    }
}

impl Hardware for Inventory {
    fn role(&self, index: usize) -> Option<worker::calibration::Role> {
        let fan = self.fans.get(index)?;
        if self.io.as_ref()?.cpu_only
            || fan.control.is_err()
            || !matches!(fan.source, Source::Board(_))
        {
            return None;
        }
        crate::identify::role(&fan.name)
    }
    fn saved_limit(&self, index: usize) -> Option<worker::calibration::Limit> {
        self.limits
            .iter()
            .find(|(name, _)| name == &self.fans[index].name)
            .map(|p| p.1)
    }
    fn paired_fan(&self, index: usize) -> bool {
        let f = &self.fans[index];
        f.control.is_ok() && matches!(f.source, Source::Board(_)) && self.saved.matches(&f.name)
    }
    fn cpu_trip(&self) -> u8 {
        self.trip
    }
    fn gpu_temperatures(&mut self, out: &mut worker::GpuTemps) {
        for gpu in &mut self.gpus {
            out.record(gpu.curve_temperature());
        }
    }
    fn writable(&self, index: usize) -> Result<()> {
        self.fans[index]
            .control
            .as_ref()
            .map(|_| ())
            .map_err(Clone::clone)
    }
    fn describe(&self) -> String {
        let gpu = if self.gpus.is_empty() {
            "-".to_owned()
        } else {
            self.gpus
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let mut lines = format!(
            "T\t{}\t{gpu}\n",
            self.cpu.as_ref().map_or("-", |c| c.label())
        );
        for (i, fan) in self.fans.iter().enumerate() {
            let reason = fan.control.as_ref().err().map_or("-", String::as_str);
            let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
            lines.push_str(&format!(
                "F\t{i}\t{}\t{}\t{reason}\n",
                fan.name, fan.initial
            ));
        }
        lines.push_str("READY");
        lines
    }
    fn select(&self, index: usize, gaming: bool) -> Result<()> {
        if index >= self.fans.len() {
            return Err("Unknown fan".into());
        }
        if gaming && self.gpus.is_empty() {
            return Err("GPU unavailable".into());
        }
        if self.io.as_ref().is_some_and(|io| io.cpu_only)
            && (gaming || self.fans[index].name != crate::startup::FAN || !self.x870)
        {
            return Err("Only the verified CPU_FAN is allowed".into());
        }
        Ok(())
    }
    fn sample(&mut self, index: usize) -> Result<(u32, u32)> {
        let temp = self.cpu.as_ref().ok_or("Missing CPU sensor")?.read()?;
        let mut rpm = 0;
        let source = &self.fans[index].source;
        if let Source::Gpu(i) = source {
            rpm = self.gpus[*i].sample()?.1;
        }
        if let Source::Board(channel) = source {
            rpm = self
                .io
                .as_ref()
                .ok_or("Controller lost")?
                .transaction(|io| {
                    let manual = self.fans[index]
                        .control
                        .as_ref()
                        .is_ok_and(|out| out.touched());
                    if io.cpu_only || self.startup_pair || self.paired_fan(index) {
                        checked_board_rpm(io, *channel, manual)
                    } else {
                        channel.rpm(io)
                    }
                })?;
        }
        if let Source::Auxiliary(channel) = source {
            rpm = self
                .aux
                .as_ref()
                .ok_or("Auxiliary controller lost")?
                .transaction(|io| channel.rpm(io))?;
        }
        if let Source::Nvidia(i, id) = source {
            rpm = self.gpus[*i]
                .nvidia
                .as_ref()
                .and_then(|nv| nv.readings())
                .and_then(|r| r.get(*id))
                .ok_or("GPU fan unavailable")?
                .0;
        }
        Ok((temp, rpm))
    }
    fn apply(&mut self, index: usize, duty: u32) -> Result<()> {
        self.write_fan(index, duty, false)
    }
    fn apply_low(&mut self, index: usize, duty: u32) -> Result<()> {
        self.role(index)
            .ok_or("Header is unavailable for low-speed control.")?;
        self.write_fan(index, duty, true)
    }
    fn restore(&mut self, index: usize) -> Result<()> {
        self.restore_fan(index)
    }
}
impl Inventory {
    fn write_fan(&mut self, index: usize, duty: u32, low: bool) -> Result<()> {
        let paired = self.paired_fan(index);
        let fan = &mut self.fans[index];
        let output = fan.control.as_mut().map_err(|e| e.clone())?;
        let Source::Board(channel) = fan.source else {
            return Err("Read-only fan".into());
        };
        self.io
            .as_ref()
            .ok_or("Controller lost")?
            .transaction(|io| {
                if (io.cpu_only || !low && self.startup_pair && channel.index == 0) && duty < 42 {
                    return Err("Below startup duty floor".into());
                }
                let current = if io.cpu_only || self.startup_pair || paired || low && self.x870 {
                    checked_board_rpm(io, channel, output.touched())?
                } else {
                    channel.rpm(io)?
                };
                if paired && !output.touched() && current > worker::Pattern::PAIRED_MAX {
                    return Err(worker::FAST_WARNING.into());
                }
                if current >= worker::FAST_TACH {
                    return Err(worker::FAST_WARNING.into());
                }
                if current < 150 {
                    return Err("Fan stalled".into());
                }
                if low && duty < 42 {
                    output.set_low(io, duty)
                } else {
                    output.set(io, duty)
                }
            })
    }
    fn restore_fan(&mut self, index: usize) -> Result<()> {
        let Ok(output) = &mut self.fans[index].control else {
            return Ok(());
        };
        if !output.touched() {
            return Ok(());
        }
        let io = self.io.as_ref().ok_or("Controller lost")?;
        let mut result = Ok(());
        for _ in 0..3 {
            result = io.transaction(|io| output.restore(io));
            if result.is_ok() {
                break;
            }
        }
        result.map_err(|e| format!("Restore unverified. Check cooling. {e}"))
    }
}
pub fn run(list: bool) -> Result<()> {
    let mut hw = inventory(!list);
    if hw.base.x870
        && !list
        && let Ok(saved) = crate::startup::saved_headers()
    {
        hw.base.check_saved(saved);
    }
    worker::run(Ok(hw), list)
}
pub fn run_startup() -> Result<()> {
    worker::run(
        (|| {
            let plan = crate::startup::for_worker()?;
            let mut hw = inventory(true);
            hw.base.startup_pair = plan.paired_board();
            hw.base.check_saved(plan.saved_headers());
            for fan in &mut hw.extra {
                fan.allow_idle();
            }
            let (cmd, cpu) = plan.authorize(&hw.describe())?;
            hw.base.limits = plan.limits();
            hw.approved = Some(cmd);
            hw.paired_cpu = cpu;
            Ok(hw)
        })(),
        false,
    )
}
fn inventory(private_ids: bool) -> crate::gpu_control::Rack<Inventory> {
    let cpu = Cpu::open().ok().filter(|cpu| cpu.read().is_ok());
    let mut inv = Inventory::detect(cpu, false);
    let mut extra = crate::gpu_control::nvidia();
    if !extra.is_empty() {
        inv.fans.retain(|f| !matches!(f.source,Source::Nvidia(..)) && !matches!(f.source,Source::Gpu(i) if inv.gpus[i].name.to_ascii_uppercase().contains("NVIDIA")));
    }
    for (i, gpu) in inv.gpus.iter().enumerate() {
        if gpu.bus.is_none() || inv.gpus.iter().filter(|g| g.bus == gpu.bus).count() != 1 {
            continue;
        }
        if let Some(fan) = gpu.radeon().and_then(|amd| amd.cooler(&gpu.name, i)) {
            inv.fans
                .retain(|f| !matches!(f.source,Source::Gpu(n) if n==i));
            extra.push(fan);
        }
    }
    if !extra.is_empty() {
        inv.fans.retain(|f| !matches!(f.source, Source::None));
    }
    let offset = inv.fans.len();
    crate::gpu_control::Rack {
        base: inv,
        offset,
        extra,
        private_ids,
        approved: None,
        paired_cpu: None,
    }
}

fn valid_pair(fan: u32, opt: u32, manual: bool) -> bool {
    if manual {
        (400..=2310).contains(&fan) && (2200..=3450).contains(&opt)
    } else {
        (450..=2300).contains(&fan) && (2350..=3400).contains(&opt)
    }
}
// Re-read the reserved tachometer in the same locked transaction as
// the selected fan. Do this before every write, including the first one.
fn checked_board_rpm(io: &Lpc, ch: Channel, manual: bool) -> Result<u32> {
    if ch.index == 0 {
        return checked_pair(io, ch, manual);
    }
    let opt = Channel {
        chip: io.chip,
        index: 4,
    };
    let band = if manual { 2200..=3450 } else { 2350..=3400 };
    if io.chip != lpc::Chip::Ite(0x8696) || io.slot != 0 || !band.contains(&opt.rpm(io)?) {
        return Err("Protected CPU_OPT signal changed.".into());
    }
    ch.rpm(io)
}
fn checked_pair(io: &Lpc, ch: Channel, manual: bool) -> Result<u32> {
    if ch.index != 0 || ch.chip != lpc::Chip::Ite(0x8696) || io.chip != ch.chip || io.slot != 0 {
        return Err("CPU_FAN mapping changed".into());
    }
    let opt = Channel {
        chip: ch.chip,
        index: 4,
    };
    confirm_pair(manual, || Ok((ch.rpm(io)?, opt.rpm(io)?)))
}
fn confirm_pair(manual: bool, mut read: impl FnMut() -> Result<(u32, u32)>) -> Result<u32> {
    let (fan, opt) = read()?;
    if valid_pair(fan, opt, manual) {
        return Ok(fan);
    }
    // Reject a stopped tach immediately. For an outlier require two fresh,
    // in-range reads before permitting any write, without widening the limits.
    let mut latest = fan;
    if fan > 0 && opt > 0 {
        for _ in 0..2 {
            let (f, p) = read()?;
            if !valid_pair(f, p, manual) {
                return Err(format!(
                    "Speed check failed. CPU_FAN {f} RPM, CPU_OPT {p} RPM."
                ));
            }
            latest = f;
        }
        return Ok(latest);
    }
    Err(format!(
        "Missing speed. CPU_FAN {fan} RPM, CPU_OPT {opt} RPM."
    ))
}
#[test]
fn outlier_requires_two_healthy_samples_and_never_ignores_stalls() {
    let bad = (900, 1322);
    let good = (910, 2780);
    let verify = |samples: Vec<_>| {
        let mut iter = samples.into_iter();
        confirm_pair(true, || iter.next().ok_or("no data".into()))
    };
    assert_eq!(verify(vec![bad, good, good]), Ok(910));
    assert!(verify(vec![bad, good, bad]).is_err());
    assert!(verify(vec![bad, bad, good]).is_err());
    assert!(verify(vec![(0, 2750), good, good]).is_err());
    assert!(verify(vec![(900, 0), good, good]).is_err());
}
#[test]
fn guarded_signature_rejects_reversed_missing_or_stalled_pump() {
    for (fan, opt) in [(0, 2900), (900, 0), (2800, 900), (1700, 1800), (810, 4000)] {
        assert!(!valid_pair(fan, opt, false));
        assert!(!valid_pair(fan, opt, true));
    }
    assert!(valid_pair(950, 2800, false));
    assert!(valid_pair(2103, 3170, true));
    assert!(!valid_pair(900, 2300, false));
}

pub fn run_cpu() -> Result<()> {
    worker::run(
        (|| {
            let mut inv = Inventory::discover()?;
            if !inv.x870 || !crate::startup::supported(&crate::machine()) {
                return Err("Unexpected CPU or board".into());
            }
            let io = inv.io.as_mut().ok_or("Missing controller")?;
            io.cpu_only = true;
            if io.chip != lpc::Chip::Ite(0x8696) || io.slot != 0 {
                return Err("Controller changed".into());
            }
            for fan in &mut inv.fans {
                if fan.name != crate::startup::FAN
                    || !matches!(fan.source, Source::Board(Channel { index: 0, .. }))
                {
                    fan.control = Err("Protected at startup".into());
                }
            }
            Ok(inv)
        })(),
        false,
    )
}
