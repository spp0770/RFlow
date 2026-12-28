use super::driver::{Bus, Driver, Lock, Module};
use crate::worker::Result;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::__cpuid;

pub enum Cpu {
    Amd(Driver, Lock),
    Intel(Driver, u32),
}

impl Cpu {
    #[cfg(target_arch = "x86_64")]
    pub fn open() -> Result<Self> {
        let v = __cpuid(0);
        let vendor = [
            v.ebx.to_le_bytes(),
            v.edx.to_le_bytes(),
            v.ecx.to_le_bytes(),
        ]
        .concat();
        match vendor.as_slice() {
            b"AuthenticAMD" => Ok(Self::Amd(Driver::load(Module::Amd)?, Lock::new(Bus::Pci)?)),
            b"GenuineIntel" if v.eax >= 6 && __cpuid(6).eax & (1 << 6) != 0 => {
                let dev = Driver::load(Module::Intel)?;
                let target = ((dev.read("ioctl_read_msr", 0x1a2)? >> 16) & 255) as u32;
                if !(60..=115).contains(&target) {
                    return Err("Invalid Intel thermal target".into());
                }
                Ok(Self::Intel(dev, target))
            }
            _ => Err("Unsupported CPU. A Ryzen-family or Intel package sensor is required.".into()),
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    pub fn open() -> Result<Self> {
        Err("Live control requires Windows x64.".into())
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Amd(..) => "AMD Tctl",
            Self::Intel(..) => "Intel package",
        }
    }
    pub fn low_limit(&self) -> bool {
        matches!(self, Self::Intel(_, temp) if *temp < 89)
    }
    pub fn read(&self) -> Result<u32> {
        match self {
            Self::Amd(dev, lock) => lock.with(|| amd(dev.read("ioctl_read_smn", 0x59800)? as u32)),
            Self::Intel(dev, target) => intel(*target, dev.read("ioctl_read_msr", 0x1b1)? as u32),
        }
    }
}

fn checked(temp: i32) -> Result<u32> {
    if !(10000..=115000).contains(&temp) {
        return Err("CPU temperature out of range".into());
    }
    Ok(temp as u32)
}
fn amd(status: u32) -> Result<u32> {
    // Use Tctl, including any positive model-specific cooling offset.
    let range = if status & (1 << 19) != 0 { 49000 } else { 0 };
    checked((status >> 21) as i32 * 125 - range)
}
fn intel(target: u32, status: u32) -> Result<u32> {
    if status & (1 << 31) == 0 || status == u32::MAX {
        return Err("Intel package temperature unavailable".into());
    }
    checked((target as i32 - ((status >> 16) & 0x7f) as i32) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thermal_registers() {
        assert_eq!(amd(501 << 21), Ok(62625));
        assert_eq!(amd((893 << 21) | (1 << 19)), Ok(62625));
        assert!(amd(0).is_err());
        assert!(amd(u32::MAX).is_err());
        assert_eq!(intel(100, 0x80250000), Ok(63000));
        assert!(intel(100, 0x00250000).is_err());
        assert!(intel(100, 0x807f0000).is_err());
    }
}
