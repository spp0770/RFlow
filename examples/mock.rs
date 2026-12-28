//! Offline process fixture for UI/pipe tests. Never packaged.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[path = "../src/worker.rs"]
mod worker;
use worker::{Hardware, Result};

struct Mock;
impl Hardware for Mock {
    fn describe(&self) -> String {
        "T\tTest CPU\tGPU\nF\t0\tCPU_FAN\t900\t-\nF\t1\tGPU fan\t990\tMonitoring only\nREADY".into()
    }
    fn select(&self, index: usize, _: bool) -> Result<()> {
        if index > 1 {
            return Err("Unknown fan".into());
        }
        Ok(())
    }
    fn sample(&mut self, index: usize, gaming: bool) -> Result<(u32, u32)> {
        Ok((
            if gaming { 79000 } else { 53000 },
            if index == 0 { 900 } else { 990 },
        ))
    }
    fn apply(&mut self, index: usize, _: u32) -> Result<()> {
        if index != 0 {
            return Err("Read-only fan".into());
        }
        Ok(())
    }
    fn restore(&mut self, _: usize) -> Result<()> {
        Ok(())
    }
}
fn main() {
    let _ = worker::run(Ok(Mock), false);
}
