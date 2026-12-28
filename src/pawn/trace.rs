//! Capture all channels under one clock. Group reads by controller so each board
//! monitor requires only one ISA lock, regardless of the number of fans.
use super::{
    Inventory, Lpc, Result, Source,
    fan::Channel,
    lpc::{Chip, Registers},
    radeon::Radeon,
};
use crate::record::Sensors;
use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};

pub fn sensors(gpu_only: bool) -> Result<impl Sensors> {
    if gpu_only {
        let mut fans = vec![];
        let gpus = Inventory::graphics(&mut fans);
        let amd = gpus.iter().map(|g| g.radeon()).collect();
        return Ok(Trace {
            cpu: None,
            io: None,
            aux: None,
            gpus,
            fans,
            ccd: vec![],
            amd,
            boards: vec![],
            last_cpu: None,
        });
    }
    let inv = Inventory::detect(
        super::Cpu::open().ok().filter(|cpu| cpu.read().is_ok()),
        true,
    );
    let ccd = inv
        .cpu
        .as_ref()
        .map_or_else(Vec::new, |cpu| cpu.ccd_registers());
    let amd = inv.gpus.iter().map(|gpu| gpu.radeon()).collect();
    let mut boards = vec![];
    for (io, aux) in [(inv.io.as_ref(), false), (inv.aux.as_ref(), true)] {
        let Some(io) = io else {
            continue;
        };
        let temps = temp_table(io.chip, inv.x870);
        let mut channels = vec![];
        for fan in &inv.fans {
            let channel = match (fan.source, aux) {
                (Source::Board(ch), false) | (Source::Auxiliary(ch), true) => ch,
                _ => continue,
            };
            let name = fan
                .name
                .split_once(" / ")
                .map_or(fan.name.as_str(), |(_, name)| name);
            channels.push((name.to_owned(), channel));
        }
        boards.push(Board {
            aux,
            temps,
            channels,
        });
    }
    Ok(Trace {
        cpu: inv.cpu,
        io: inv.io,
        aux: inv.aux,
        gpus: inv.gpus,
        fans: inv.fans,
        ccd,
        amd,
        boards,
        last_cpu: None,
    })
}

fn temp_table(chip: Chip, x870: bool) -> &'static [(&'static str, u16)] {
    match chip {
        Chip::Ite(0x8696) if x870 => &[
            ("System_1_C", 0x29),
            ("PCH_C", 0x2a),
            ("Board_CPU_C", 0x2b),
            ("PCIe_x16_C", 0x2c),
            ("VRM_MOS_C", 0x2d),
        ],
        Chip::Ite(0x8695) if x870 => &[("PCIe_x4_C", 0x29), ("System_2_C", 0x2b)],
        // Common whole-degree inputs documented in Linux it87.c and
        // nct6775-core.c. Their actual wiring depends on the motherboard.
        // Never feed these unlabelled readings to the control worker.
        Chip::Ite(_) => &[
            ("ITE input 1_C", 0x29),
            ("ITE input 2_C", 0x2a),
            ("ITE input 3_C", 0x2b),
        ],
        Chip::Nct(_) => &[("Nuvoton input 1_C", 0x27), ("Nuvoton input 2_C", 0x150)],
    }
}
struct Board {
    aux: bool,
    temps: &'static [(&'static str, u16)],
    channels: Vec<(String, Channel)>,
}
impl Board {
    fn read_inputs(&self, io: &impl Registers, out: &mut Vec<Option<f64>>) {
        for (_, reg) in self.temps {
            out.push(
                io.read(*reg)
                    .ok()
                    .filter(|v| (1..=125).contains(v))
                    .map(f64::from),
            );
        }
        for (_, ch) in &self.channels {
            out.push(ch.rpm(io).ok().map(f64::from));
        }
    }
    fn sample(&self, io: &Lpc, out: &mut Vec<Option<f64>>) {
        let start = out.len();
        if io
            .transaction(|io| {
                self.read_inputs(io, out);
                Ok(())
            })
            .is_err()
        {
            out.truncate(start);
            out.resize(start + self.temps.len() + self.channels.len(), None);
        }
    }
}

#[cfg(test)]
#[test]
fn x870_acquisition_keeps_failed_channels_and_never_writes() {
    struct Monitor;
    impl Registers for Monitor {
        fn read(&self, reg: u16) -> Result<u8> {
            match reg {
                0x29 => Ok(40),
                0x2a => Ok(255),
                0x2b => Ok(55),
                0x2d => Ok(48),
                0x0c => Ok(0x20),
                0x82 => Ok(250),
                0x83 => Ok(0),
                0x13 => Ok(0),
                _ => Err("unavailable".into()),
            }
        }
        fn write(&self, _: u16, _: u8) -> Result<()> {
            panic!("recording must not write fan settings")
        }
    }
    let mut row = vec![];
    for (chip, index) in [(Chip::Ite(0x8696), 4), (Chip::Ite(0x8695), 2)] {
        let channel = Channel { chip, index };
        Board {
            aux: index == 2,
            temps: temp_table(chip, true),
            channels: vec![(channel.protected_name(true).unwrap().into(), channel)],
        }
        .read_inputs(&Monitor, &mut row);
    }
    assert_eq!(
        row,
        [
            Some(40.),
            None,
            Some(55.),
            None,
            Some(48.),
            Some(2700.),
            Some(40.),
            Some(55.),
            Some(0.)
        ]
    );
}

struct Trace {
    cpu: Option<super::Cpu>,
    io: Option<Lpc>,
    aux: Option<Lpc>,
    gpus: Vec<super::Gpu>,
    fans: Vec<super::Fan>,
    ccd: Vec<(String, u64)>,
    amd: Vec<Option<Radeon>>,
    boards: Vec<Board>,
    last_cpu: Option<(u64, u64)>,
}
fn busy(last: &mut Option<(u64, u64)>) -> Option<f64> {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    let total = ticks(kernel) + ticks(user);
    let idle = ticks(idle);
    let (t0, i0) = last.replace((total, idle))?;
    let dt = total.checked_sub(t0)?;
    let used = dt.checked_sub(idle.checked_sub(i0)?)?;
    if dt == 0 {
        return None;
    }
    Some(100. * used as f64 / dt as f64)
}

impl Sensors for Trace {
    fn columns(&self) -> Vec<String> {
        let mut names = vec![];
        if self.cpu.is_some() {
            names.push("CPU_package_C".into());
        }
        names.push("CPU_busy_pct".into());
        names.extend(self.ccd.iter().map(|(name, _)| name.clone()));
        for b in &self.boards {
            names.extend(b.temps.iter().map(|(n, _)| n.to_string()));
            names.extend(b.channels.iter().map(|(name, _)| format!("{name}_RPM")));
        }
        for (i, gpu) in self.gpus.iter().enumerate() {
            let id = format!("GPU{} {}", i + 1, gpu.name);
            names.push(format!("{id} core_C"));
            if self.amd[i].is_some() {
                names.push(format!("{id} SoC_C"));
            }
            if gpu.nvidia.is_some() {
                names.extend(
                    ["hotspot_C", "memory_junction_C", "busy_pct"].map(|n| format!("{id} {n}")),
                );
            }
            for fan in &self.fans {
                match fan.source {
                    Source::Nvidia(idx, _) if idx == i => {
                        let fan_label = fan.name.rsplit(" / ").next().unwrap();
                        names.push(format!("{id} {fan_label}_RPM"));
                        names.push(format!("{id} {fan_label}_pct"));
                    }
                    Source::Gpu(idx) if idx == i => names.push(format!("{id} fan_RPM")),
                    _ => {}
                }
            }
        }
        names
    }
    fn read(&mut self, out: &mut Vec<Option<f64>>) {
        if let Some(cpu) = &self.cpu {
            out.push(cpu.read().ok().map(|t| t as f64 / 1000.));
        }
        out.push(busy(&mut self.last_cpu));
        for (_, reg) in &self.ccd {
            out.push(self.cpu.as_ref().and_then(|cpu| cpu.ccd(*reg)));
        }
        for b in &self.boards {
            let io = if b.aux { &self.aux } else { &self.io };
            if let Some(io) = io {
                b.sample(io, out);
            }
        }
        for (i, gpu) in self.gpus.iter().enumerate() {
            let base = gpu.sample().ok();
            out.push(base.map(|s| s.0 as f64 / 1000.));
            if let Some(amd) = &self.amd[i] {
                out.push(amd.soc());
            }
            let status = gpu.nvidia.as_ref().and_then(|nv| {
                out.extend(nv.temperatures());
                out.push(nv.load());
                nv.readings()
            });
            for fan in &self.fans {
                match fan.source {
                    Source::Nvidia(idx, id) if idx == i => {
                        let f = status.as_ref().and_then(|s| s.get(id));
                        out.push(f.map(|(rpm, _)| rpm as f64));
                        out.push(f.and_then(|(_, pct)| pct.map(f64::from)));
                    }
                    Source::Gpu(idx) if idx == i => out.push(base.map(|s| s.1 as f64)),
                    _ => {}
                }
            }
        }
    }
}
