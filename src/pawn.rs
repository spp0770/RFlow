//! Native Windows worker. A scan owns its sensor handles for one interactive session.
mod cpu;
mod driver;
mod fan;
mod gpu;
mod lpc;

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
        }
    }
}

enum Source {
    Board(Channel),
    Gpu(usize),
    None,
}
struct Fan {
    name: String,
    initial: u32,
    source: Source,
    control: Result<Output>,
}
struct Inventory {
    cpu: Cpu,
    gpus: Vec<Gpu>,
    io: Option<Lpc>,
    fans: Vec<Fan>,
}

impl Inventory {
    fn discover() -> Result<Self> {
        let cpu = Cpu::open()?;
        cpu.read()?;
        let vendor = Vendor::from_name(&crate::windows::board_vendor());
        let board = crate::machine().board.to_ascii_uppercase();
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
                    let rpm = channel.rpm(io)?;
                    if rpm == 0 && header.is_none() {
                        continue;
                    }
                    let label = header
                        .map(String::from)
                        .unwrap_or_else(|| format!("Fan {} (unmapped)", index + 1));
                    found.push(Fan {
                        name: format!("{} / {label}", io.chip.label()),
                        initial: rpm,
                        source: Source::Board(channel),
                        control: channel.output(io, header, rpm, cpu.low_limit()),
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
        let gpus = Gpu::discover();
        for (i, gpu) in gpus.iter().enumerate() {
            if let Ok((_, rpm @ 1..)) = gpu.sample() {
                fans.push(Fan {
                    name: format!("{} / fan", gpu.name),
                    initial: rpm,
                    source: Source::Gpu(i),
                    control: Err("GPU fans are monitor only.".into()),
                });
            }
        }
        Ok(Self {
            cpu,
            gpus,
            io: controller.ok(),
            fans,
        })
    }
}
impl Hardware for Inventory {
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
        let mut lines = format!("T\t{}\t{gpu}\n", self.cpu.label());
        for (i, fan) in self.fans.iter().enumerate() {
            let reason = fan.control.as_ref().err().map_or("-", String::as_str);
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
        Ok(())
    }
    fn sample(&mut self, index: usize, gaming: bool) -> Result<(u32, u32)> {
        let mut temp = self.cpu.read()?;
        let mut rpm = 0;
        let source = &self.fans[index].source;
        for (i, gpu) in self.gpus.iter().enumerate() {
            let selected = matches!(source, Source::Gpu(id) if *id == i);
            if selected || gaming {
                let (gpu_temp, gpu_rpm) = gpu.sample()?;
                if gaming {
                    temp = temp.max(gpu_temp);
                }
                if selected {
                    rpm = gpu_rpm;
                }
            }
        }
        if let Source::Board(channel) = source {
            rpm = self
                .io
                .as_ref()
                .ok_or("Controller lost")?
                .transaction(|io| channel.rpm(io))?;
        }
        Ok((temp, rpm))
    }
    fn apply(&mut self, index: usize, duty: u32) -> Result<()> {
        let fan = &mut self.fans[index];
        let output = fan.control.as_mut().map_err(|e| e.clone())?;
        let Source::Board(channel) = fan.source else {
            return Err("Read-only fan".into());
        };
        self.io
            .as_ref()
            .ok_or("Controller lost")?
            .transaction(|io| {
                if !(150..=10000).contains(&channel.rpm(io)?) {
                    return Err("Fan stalled".into());
                }
                output.set(io, duty)
            })
    }
    fn restore(&mut self, index: usize) -> Result<()> {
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
    worker::run(Inventory::discover(), list)
}
