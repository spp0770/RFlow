use super::driver::{Bus, Driver, Lock, Module};
use crate::worker::Result;
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::__cpuid;

pub enum Cpu {
    Amd(Driver, Lock),
    Intel(Driver, u32, u8),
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
                let register = dev.read("ioctl_read_msr", 0x1a2)?;
                let target = ((register >> 16) & 255) as u32;
                if !(60..=115).contains(&target) {
                    return Err("Invalid Intel thermal target".into());
                }
                // The temperature readout is relative to TjMax even if
                // firmware configured an earlier TCC activation point.
                // Use the widest offset mask conservatively across models.
                let offset = ((register >> 24) & 0x7f) as u8;
                Ok(Self::Intel(
                    dev,
                    target,
                    (target as u8).saturating_sub(offset),
                ))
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
    pub fn ccd_registers(&self) -> Vec<(String, u64)> {
        #[cfg(target_arch = "x86_64")]
        if let Self::Amd(..) = self {
            let sig = __cpuid(1).eax;
            let family = ((sig >> 8) & 15) + ((sig >> 20) & 255);
            let model = ((sig >> 12) & 0xf0) | ((sig >> 4) & 15);
            // Family/model offsets and valid bit as documented by Linux k10temp.
            let (base, count) = match (family, model) {
                (0x17, 0x31 | 0x47 | 0x60 | 0x68 | 0x71)
                | (0x19, 0x00 | 0x01 | 0x08 | 0x21 | 0x50..=0x5f) => (0x59954, 8),
                (0x19, 0x60..=0x7f) | (0x1a, 0x40..=0x4f) => (0x59b08, 8),
                (0x19, 0x40..=0x4f) | (0x17, 0xa0..=0xaf) => (0x59b00, 8),
                _ => return vec![],
            };
            return (0..count)
                .filter_map(|i| {
                    let reg = base + i * 4;
                    self.ccd(reg).map(|_| (format!("CPU_CCD{}_C", i + 1), reg))
                })
                .collect();
        }
        vec![]
    }
    pub fn ccd(&self, reg: u64) -> Option<f64> {
        let Self::Amd(dev, lock) = self else {
            return None;
        };
        decode_ccd(lock.with(|| dev.read("ioctl_read_smn", reg)).ok()? as u32)
    }
    pub fn low_limit(&self) -> bool {
        matches!(self, Self::Intel(_, _, temp) if *temp < 89)
    }
    pub fn read(&self) -> Result<u32> {
        match self {
            Self::Amd(dev, lock) => lock.with(|| amd(dev.read("ioctl_read_smn", 0x59800)? as u32)),
            Self::Intel(dev, target, _) => {
                intel(*target, dev.read("ioctl_read_msr", 0x1b1)? as u32)
            }
        }
    }
}

fn decode_ccd(raw: u32) -> Option<f64> {
    let c = f64::from(raw & 0x7ff) * 0.125 - 49.;
    (raw & 0x800 != 0 && (1.0..=125.).contains(&c)).then_some(c)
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
        assert_eq!(decode_ccd(0x800 | 868), Some(59.5));
        assert_eq!(decode_ccd(868), None);
        assert_eq!(decode_ccd(u32::MAX), None);
        assert_eq!(amd(501 << 21), Ok(62625));
        assert_eq!(amd((893 << 21) | (1 << 19)), Ok(62625));
        assert!(amd(0).is_err());
        assert!(amd(u32::MAX).is_err());
        assert_eq!(intel(100, 0x80250000), Ok(63000));
        assert!(intel(100, 0x00250000).is_err());
        assert!(intel(100, 0x807f0000).is_err());
    }
}
