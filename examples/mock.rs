//! Offline process fixture for UI/pipe tests. Never packaged.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[path = "../src/worker.rs"]
#[allow(dead_code)]
mod worker;
mod usb {
    pub fn screen() -> crate::worker::Screen {
        crate::worker::Screen::new(|| None, std::time::Duration::ZERO)
    }
}
use worker::{Hardware, Result};

struct Mock {
    duty: [u32; 4],
    mode: String,
    cycles: u32,
    samples: u32,
}
impl Hardware for Mock {
    fn role(&self, index: usize) -> Option<worker::calibration::Role> {
        match index {
            0 => Some(worker::calibration::Role::Cpu),
            2 => Some(worker::calibration::Role::Case),
            3 if self.mode == "--saved-calibration" => Some(worker::calibration::Role::Case),
            _ => None,
        }
    }
    fn apply_low(&mut self, index: usize, duty: u32) -> Result<()> {
        if self.role(index).is_none() {
            return Err("Protected".into());
        }
        self.apply(index, duty)
    }
    fn nvidia(&self, index: usize) -> Option<worker::Nvidia> {
        (self.mode == "--fake-nv" && matches!(index, 3 | 4)).then_some(worker::Nvidia {
            card: 0,
            minimum: 30,
        })
    }
    fn minimum(&self, index: usize) -> u32 {
        if index == 0 && self.mode.starts_with("--saved-") {
            42
        } else {
            self.nvidia(index).map_or(40, |n| u32::from(n.minimum))
        }
    }
    fn paired_fan(&self, index: usize) -> bool {
        self.mode == "--saved-plateau" && matches!(index, 0 | 2 | 3)
    }
    fn describe(&self) -> String {
        if self.mode == "--fake-nv" {
            return "T\tTest CPU\tGPU\nF\t0\tCPU_FAN\t900\t-\nF\t1\tCPU_OPT\t2850\tProtected pump\nF\t2\tSYS_FAN2\t850\t-\nG\t3\tRTX 3080 / fan 1\t910\t-\tNVML:30\nG\t4\tRTX 3080 / fan 2\t980\t-\tNVML:30\nREADY".into();
        }
        if self.mode == "--saved-plateau" {
            return "T\tTest CPU\tGPU\nF\t0\tIT8696E / CPU_FAN\t2090\t-\nF\t1\tIT8696E / CPU_OPT\t3111\tProtected pump\nF\t2\tIT8696E / SYS_FAN2\t1709\t-\nF\t3\tIT8696E / SYS_FAN3\t1709\t-\nREADY".into();
        }
        if self.mode.starts_with("--saved-") {
            return "T\tTest CPU\tGPU\nF\t0\tIT8696E / CPU_FAN\t900\t-\nF\t1\tIT8696E / CPU_OPT\t2850\tProtected pump\nF\t2\tIT8696E / SYS_FAN2\t850\t-\nF\t3\tIT8696E / SYS_FAN3\t780\t-\nREADY".into();
        }
        "T\tTest CPU\tGPU\nF\t0\tCPU_FAN\t900\t-\nF\t1\tGPU fan\t990\tMonitoring only\nF\t2\tSYS_FAN2\t850\t-\nG\t3\tRTX 3080 / fan 1\t2850\t-\nG\t4\tRTX 3080 / fan 2\t2990\t-\nF\t5\tCPU_OPT\t2700\tProtected pump\nREADY".into()
    }
    fn select(&self, index: usize, _: bool) -> Result<()> {
        if index > 5 {
            return Err("Unknown fan".into());
        }
        Ok(())
    }
    fn gpu_temperatures(&mut self, out: &mut worker::GpuTemps) {
        if self.mode == "--saved-gap" && matches!(self.cycles, 3 | 6..=8) {
            out.record(None);
        } else {
            out.record(Some(if self.mode == "--saved-gap" {
                67000
            } else {
                79000
            }));
        }
    }
    fn sample(&mut self, index: usize) -> Result<(u32, u32)> {
        if self.mode == "--saved-calibration" && self.duty[index] > 0 {
            return Ok((51000, self.duty[index] * [21, 0, 17, 14][index]));
        }
        if self.mode == "--fake-nv" && index == 4 && self.cycles >= 3 {
            return Ok((53000, 0));
        }
        if self.mode == "--saved-plateau" {
            if index == 0 {
                self.samples += 1;
            }
            let cpu = if self.samples <= 16 || self.cycles > 0 {
                2090
            } else {
                1255
            };
            return Ok((72000, [cpu, 3111, 1709, 1714][index]));
        }
        if self.mode.starts_with("--saved-") {
            if self.cycles >= 2 && index == 0 {
                match self.mode.as_str() {
                    "--saved-timeout" | "--saved-unrestored" => {
                        return Err(worker::HEARTBEAT.into());
                    }
                    "--saved-stall" => return Ok((51000, 0)),
                    "--saved-low" => return Ok((51000, 300)),
                    "--saved-pump" => return Ok((51000, 2900)),
                    _ => {}
                }
            }
            let rpm = if index == 0 && self.cycles > 0 {
                1800
            } else {
                [900, 2850, 850, 780][index]
            };
            return Ok((53000, rpm));
        }
        if index == 0 && self.cycles >= 4 {
            match self.mode.as_str() {
                "--fake-heat" => return Ok((87000, 1600)),
                "--fake-stall" => return Ok((49000, 0)),
                _ => {}
            }
        }
        Ok((
            if index >= 3 { 67000 } else { 53000 },
            [900, 990, 850, 2850, 2990, 2700][index],
        ))
    }
    fn writable(&self, index: usize) -> Result<()> {
        if matches!(index, 0 | 2..=4) {
            Ok(())
        } else {
            Err("Read-only fan".into())
        }
    }
    fn graphics_fan(&self, index: usize) -> bool {
        !self.mode.starts_with("--saved-") && matches!(index, 3 | 4)
    }
    fn apply(&mut self, index: usize, percent: u32) -> Result<()> {
        if self.mode == "--saved-calibration" {
            if index == 1 {
                return Err("Pump write".into());
            }
            self.duty[index] = percent;
        }
        if index == 0 {
            self.cycles += 1;
        }
        if self.writable(index).is_err() {
            return Err("Read-only fan".into());
        }
        Ok(())
    }
    fn restore(&mut self, _: usize) -> Result<()> {
        if self.mode == "--saved-unrestored" {
            return Err("Failed to restore".into());
        }
        Ok(())
    }
}
fn main() {
    let _ = worker::run(
        Ok(Mock {
            duty: [0; 4],
            mode: std::env::args().nth(1).unwrap_or_default(),
            cycles: 0,
            samples: 0,
        }),
        false,
    );
}
