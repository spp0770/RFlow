//! Controller registers are indexed by tachometer channel, never by the GUI row.
//! Header routing varies between boards even when the monitor chip is identical.
use super::lpc::{Chip, Registers};
use crate::worker::Result;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Vendor {
    Gigabyte,
    Asus,
    Other,
}
impl Vendor {
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_uppercase().as_str() {
            "GIGABYTE TECHNOLOGY CO., LTD." | "GIGABYTE" => Self::Gigabyte,
            "ASUSTEK COMPUTER INC." | "ASUS" => Self::Asus,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Channel {
    pub chip: Chip,
    pub index: usize,
}

impl Channel {
    // These are exact board identifiers. A missing entry cannot be armed.
    pub fn header(self, vendor: Vendor, board: &str, slot: u8) -> Option<&'static str> {
        use Chip::*;
        use Vendor::*;
        let common = ["CPU_FAN", "SYS_FAN1", "SYS_FAN2", "SYS_FAN3"];
        match (vendor, self.chip, board) {
            (
                Gigabyte,
                Ite(0x8696),
                "X870 AORUS ELITE WIFI7 ICE"
                | "X870 AORUS ELITE WIFI7"
                | "X870E AORUS PRO"
                | "X870E AORUS PRO ICE"
                | "X870E AORUS XTREME AI TOP",
            )
            | (
                Gigabyte,
                Ite(0x8689),
                "B650 EAGLE AX"
                | "B650 AORUS ELITE"
                | "B650 AORUS ELITE AX"
                | "B650 AORUS ELITE V2"
                | "B650 AORUS ELITE AX V2"
                | "B650 AORUS ELITE AX ICE"
                | "B650 GAMING X AX"
                | "B650E AORUS ELITE AX ICE"
                | "B650M AORUS PRO"
                | "B650M AORUS PRO AX"
                | "B650M AORUS ELITE"
                | "B650M AORUS ELITE AX"
                | "X670E AORUS XTREME"
                | "Z790 GAMING X"
                | "Z790 GAMING X AX",
            ) if slot == 0 => common.get(self.index).copied(),
            (
                Gigabyte,
                Ite(0x8689),
                "Z790 UD" | "Z790 UD AC" | "Z790 AORUS PRO X" | "Z690 AORUS PRO"
                | "Z690 AORUS ULTRA" | "Z690 AORUS MASTER",
            ) if slot == 0 => common[..3].get(self.index).copied(),
            (Asus, Nct(0xd802), "PRIME B650-PLUS") | (Asus, Nct(0xd806), "PRIME X870-P") => {
                ["CHA_FAN1", "CPU_FAN", "CHA_FAN2", "CHA_FAN3"]
                    .get(self.index)
                    .copied()
            }
            _ => None,
        }
    }

    // These display names never enter the writable channel allowlist.
    pub fn protected_name(self, x870: bool) -> Option<&'static str> {
        if !x870 {
            return None;
        }
        match (self.chip, self.index) {
            (Chip::Ite(0x8696), 4) => Some("CPU_OPT"),
            (Chip::Ite(0x8695), 0) => Some("FAN5_PUMP"),
            (Chip::Ite(0x8695), 1) => Some("FAN6_PUMP"),
            (Chip::Ite(0x8695), 2) => Some("SYS_FAN4"),
            _ => None,
        }
    }
    pub fn rpm(self, io: &impl Registers) -> Result<u32> {
        let i = self.index;
        match self.chip {
            Chip::Ite(_) => {
                let lo = [0x0d, 0x0e, 0x0f, 0x80, 0x82, 0x4c][i];
                let hi = [0x18, 0x19, 0x1a, 0x81, 0x83, 0x4d][i];
                let enabled = if i < 3 {
                    io.read(0x13)? & (0x10 << i) != 0
                } else {
                    io.read(0x0c)? & [0x10, 0x20, 4][i - 3] != 0
                };
                if !enabled {
                    return Ok(0);
                }
                // The counter can roll across a 256-count boundary while the
                // two bytes are read. Never use a mixed sample for a guard.
                let count = u32::from(stable_count(io, lo, hi)?);
                if !(64..65535).contains(&count) {
                    return Ok(0);
                }
                Ok(675000u32.div_ceil(count))
            }
            Chip::Nct(_) => {
                let reg = [0x4b0, 0x4b2, 0x4b4, 0x4b6, 0x4b8, 0x4ba, 0x4cc][i];
                let count = ((io.read(reg)? as u32) << 5) | (io.read(reg + 1)? & 31) as u32;
                if !(45..8191).contains(&count) {
                    return Ok(0);
                }
                Ok(1350000u32.div_ceil(count))
            }
        }
    }

    pub fn output(
        self,
        io: &impl Registers,
        header: Option<&str>,
        rpm: u32,
        low_limit: bool,
    ) -> Result<Output> {
        if !header.is_some_and(crate::identify::named_fan)
            || self.index >= 4
            || self.chip == Chip::Ite(0x8695)
        {
            return Err("Reserved or unmapped header. Monitoring only.".into());
        }
        if low_limit {
            return Err("CPU thermal target too low for control.".into());
        }
        if rpm >= crate::worker::FAST_TACH {
            return Err(crate::worker::FAST_WARNING.into());
        }
        if !(150..=10000).contains(&rpm) {
            return Err("Check RPM and rescan with the fan spinning.".into());
        }
        let i = self.index;
        let (mode, duty, mask) = match self.chip {
            Chip::Ite(_) => (
                [0x15, 0x16, 0x17, 0x7f][i],
                [0x63, 0x6b, 0x73, 0x7b][i],
                0x80,
            ),
            Chip::Nct(_) => {
                let bank = [0x100, 0x200, 0x300, 0x800][i];
                (bank + 2, bank + 9, 0xf0)
            }
        };
        if matches!(self.chip, Chip::Ite(_)) && i < 3 && io.read(0x13)? & (1 << i) == 0 {
            return Err("Firmware has disabled this fan output. Monitoring only.".into());
        }
        let original = io.read(mode)?;
        if original == 0xff
            || !matches!(
                (mask, original & mask),
                (0x80, 0x80) | (0xf0, 0x10 | 0x20 | 0x40)
            )
        {
            return Err("No restorable automatic fan mode. Monitoring only.".into());
        }
        // On ITE the automatic duty is a live readout, not a setting to write back.
        let command = if mask == 0xf0 {
            Some(io.read(duty)?)
        } else {
            None
        };
        let manual = if self.chip == Chip::Ite(0x8689) {
            0x7f
        } else {
            original & !mask
        };
        Ok(Output {
            mode,
            duty,
            original,
            manual,
            enable_bit: if mask == 0x80 && i < 3 { 1 << i } else { 0 },
            command,
            last: None,
            touched: false,
        })
    }
}
fn stable_count(io: &impl Registers, lo: u16, hi: u16) -> Result<u16> {
    for _ in 0..3 {
        let upper = io.read(hi)?;
        let lower = io.read(lo)?;
        if upper == io.read(hi)? {
            return Ok(u16::from_le_bytes([lower, upper]));
        }
    }
    Err("Tachometer count unstable".into())
}

pub struct Output {
    mode: u16,
    enable_bit: u8,
    duty: u16,
    original: u8,
    manual: u8,
    command: Option<u8>,
    last: Option<u8>,
    touched: bool,
}

impl Output {
    pub fn touched(&self) -> bool {
        self.touched
    }
    fn verify(&self, io: &impl Registers, expected: u8) -> Result<()> {
        if io.read(self.mode)? != self.manual || io.read(self.duty)? != expected {
            return Err("PWM readback mismatch. Check for another controller.".into());
        }
        Ok(())
    }
    pub fn set(&mut self, io: &impl Registers, percent: u32) -> Result<()> {
        if !(40..=100).contains(&percent) {
            return Err("Duty out of range".into());
        }
        self.write_pwm(io, percent)
    }
    pub fn set_low(&mut self, io: &impl Registers, percent: u32) -> Result<()> {
        if self.last.is_none()
            || !(u32::from(crate::worker::calibration::LOWEST_TEST)..42).contains(&percent)
        {
            return Err("Invalid low-speed step".into());
        }
        self.write_pwm(io, percent)
    }
    fn write_pwm(&mut self, io: &impl Registers, percent: u32) -> Result<()> {
        if self.enable_bit != 0 && io.read(0x13)? & self.enable_bit == 0 {
            return Err("Fan enable flag changed. Rescan.".into());
        }
        let target = ((percent * 255 + 50) / 100) as u8;
        if let Some(last) = self.last {
            self.verify(io, last)?;
            if target == last {
                return Ok(());
            }
        } else {
            if target != 255 || self.touched || io.read(self.mode)? != self.original {
                return Err("Fan mode changed or initial command unsafe. Rescan.".into());
            }
            if let Some(saved) = self.command
                && io.read(self.duty)? != saved
            {
                return Err("PWM command changed. Rescan.".into());
            }
            // Mark before I/O, even if a command takes effect but returns a transport error.
            self.touched = true;
            if self.command.is_some() {
                io.write(self.duty, 255)?;
                if io.read(self.duty)? != 255 {
                    return Err("Cannot prepare full cooling".into());
                }
            }
            io.write(self.mode, self.manual)?;
            if self.command.is_some() {
                self.verify(io, target)?;
                self.last = Some(target);
                return Ok(());
            }
        }
        io.write(self.duty, target)?;
        self.verify(io, target)?;
        self.last = Some(target);
        Ok(())
    }
    pub fn restore(&mut self, io: &impl Registers) -> Result<()> {
        if !self.touched {
            return Ok(());
        }
        let current = io.read(self.mode)?;
        if current == self.manual {
            // Prioritize returning to firmware even if setting full speed fails.
            let _ = io.write(self.duty, 255);
            io.write(self.mode, self.original)?;
        }
        if io.read(self.mode)? != self.original {
            return Err("Fan mode restore unverified. Check cooling.".into());
        }
        if let Some(saved) = self.command {
            io.write(self.duty, saved)?;
            if io.read(self.duty)? != saved {
                return Err("PWM command restore unverified. Check cooling.".into());
            }
        }
        self.touched = false;
        self.last = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
