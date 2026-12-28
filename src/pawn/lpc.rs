//! Discovery through the official LpcIO module. No arbitrary port scans, EC access,
//! firmware unlocks, pin reconfiguration or writes to shared fan-enable registers.
use super::driver::{Bus, Driver, Lock, Module};
use crate::worker::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chip {
    Ite(u16),
    Nct(u16),
}
impl Chip {
    fn identify(ite: bool, id: u16) -> Option<Self> {
        match (ite, id) {
            (true, 0x8620 | 0x8628 | 0x8686 | 0x8688 | 0x8689 | 0x8696) => Some(Self::Ite(id)),
            (
                false,
                0xc560..=0xc56f
                | 0xc803
                | 0xc911
                | 0xc913
                | 0xd121
                | 0xd352
                | 0xd423
                | 0xd451
                | 0xd42b
                | 0xd802
                | 0xd806,
            ) => Some(Self::Nct(id)),
            _ => None,
        }
    }
    pub fn count(self) -> usize {
        match self {
            Self::Ite(0x8695) => 3,
            Self::Nct(0xc560..=0xc56f) | Self::Ite(0x8620) => 5,
            Self::Nct(0xd451 | 0xd42b | 0xd802 | 0xd806) => 7,
            _ => 6,
        }
    }
    pub fn label(self) -> String {
        match self {
            Self::Ite(0x8695) => "IT87952E".into(),
            Self::Ite(id) => format!("IT{id:04X}E"),
            Self::Nct(id) => format!("Nuvoton {id:04X}"),
        }
    }
}

pub trait Registers {
    fn read(&self, reg: u16) -> Result<u8>;
    fn write(&self, reg: u16, value: u8) -> Result<()>;
}

pub struct Lpc {
    pub cpu_only: bool,
    dev: Driver,
    lock: Lock,
    pub chip: Chip,
    base: u16,
    pub slot: u8,
}

fn port_out(dev: &Driver, port: u16, byte: u8) -> Result<()> {
    dev.send("ioctl_pio_outb", &[port.into(), byte.into()])
}
fn port_in(dev: &Driver, port: u16) -> Result<u8> {
    dev.read("ioctl_pio_inb", port.into())?
        .try_into()
        .map_err(|_| "Invalid port reply".into())
}

fn probe(dev: &Driver, slot: u8, ite: bool) -> Result<Option<(Chip, u16)>> {
    dev.send("ioctl_select_slot", &[slot.into()])?;
    let port = if slot == 0 { 0x2e } else { 0x4e };
    // The Gigabyte secondary chip may already be in configuration mode.
    // Re-entering it in this state can return a spurious ID. Never reset its EC.
    let secondary = ite && slot == 1;
    let keys: &[u8] = if secondary {
        match dev.read("ioctl_superio_inw", 0x20)? {
            0xffff => &[0x87, 0x01, 0x55, 0xaa],
            0x8695 => &[],
            _ => return Ok(None),
        }
    } else if ite {
        &[0x87, 0x01, 0x55, 0x55]
    } else {
        &[0x87, 0x87]
    };
    let result = (|| {
        for &byte in keys {
            port_out(dev, port, byte)?;
        }
        let id = dev.read("ioctl_superio_inw", 0x20)? as u16;
        let detected = if secondary {
            (id == 0x8695).then_some(Chip::Ite(id))
        } else {
            Chip::identify(ite, id)
        };
        let Some(chip) = detected else {
            return Ok(None);
        };
        if dev.read("ioctl_superio_inw", 0x20)? != id as u64 {
            return Err("Unstable Super I/O identity".into());
        }
        let previous = dev.read("ioctl_superio_inb", 7)?;
        // find_bars enumerates logical devices. Restore the selected device on every path.
        let check = (|| {
            dev.send("ioctl_find_bars", &[])?;
            let ldn = if ite { 4 } else { 11 };
            dev.send("ioctl_superio_outb", &[7, ldn])?;
            if dev.read("ioctl_superio_inb", 7)? != ldn
                || dev.read("ioctl_superio_inb", 0x30)? & 1 == 0
            {
                return Err("Hardware monitor disabled".into());
            }
            if !ite && dev.read("ioctl_superio_inb", 0x28)? & 0x10 != 0 {
                return Err("Nuvoton monitor locked by firmware".into());
            }
            let base = dev.read("ioctl_superio_inw", 0x60)?;
            if !(0x100..=0xfff8).contains(&base)
                || base & 7 != 0
                || base != dev.read("ioctl_superio_inw", 0x60)?
            {
                return Err("Invalid hardware monitor address".into());
            }
            Ok(Some((chip, base as u16)))
        })();
        dev.send("ioctl_superio_outb", &[7, previous])?;
        check
    })();
    if secondary {
        return result;
    }
    if ite {
        dev.send("ioctl_superio_outb", &[2, 2])?;
    } else {
        port_out(dev, port, 0xaa)?;
    }
    result
}

impl Lpc {
    pub fn discover(gigabyte: bool) -> Result<Self> {
        let dev = Driver::load(Module::Lpc)?;
        let lock = Lock::new(Bus::Isa)?;
        // This selects only the primary controller.
        let candidates: &[(u8, bool)] = if gigabyte {
            &[(0, true), (0, false)]
        } else {
            &[(0, false), (1, false), (0, true)]
        };
        for &(slot, ite) in candidates {
            if let Some((chip, base)) = lock.with(|| probe(&dev, slot, ite))? {
                let io = Self {
                    cpu_only: false,
                    dev,
                    lock,
                    chip,
                    base,
                    slot,
                };
                io.transaction(|_| Ok(()))?;
                return Ok(io);
            }
        }
        Err("No supported motherboard controller detected".into())
    }

    pub fn secondary(&self) -> Result<Self> {
        if self.chip != Chip::Ite(0x8696) || self.slot != 0 {
            return Err("Unexpected primary controller".into());
        }
        let dev = Driver::load(Module::Lpc)?;
        let lock = Lock::new(Bus::Isa)?;
        let (chip, base) = lock
            .with(|| probe(&dev, 1, true))?
            .ok_or("IT87952E unavailable")?;
        if base == self.base {
            return Err("Duplicate monitor address".into());
        }
        let aux = Self {
            cpu_only: false,
            dev,
            lock,
            chip,
            base,
            slot: 1,
        };
        aux.transaction(|_| Ok(()))?;
        Ok(aux)
    }

    fn select(&self, reg: u16) -> Result<()> {
        if matches!(self.chip, Chip::Nct(_)) {
            self.bank((reg >> 8) as u8)?;
        }
        port_out(&self.dev, self.base + 5, reg as u8)
    }
    fn bank(&self, bank: u8) -> Result<()> {
        port_out(&self.dev, self.base + 5, 0x4e)?;
        port_out(&self.dev, self.base + 6, bank)
    }
    pub fn transaction<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        self.lock.with(|| match self.chip {
            Chip::Ite(id) => {
                if id == 0x8689 && self.read(6)? & 0x60 != 0 {
                    return Err("ITE monitor bank changed".into());
                }
                if !matches!(self.read(0x58)?, 0x90 | 0x7f) || self.read(0)? & 0x10 == 0 {
                    return Err("ITE identity check failed".into());
                }
                f(self)
            }
            Chip::Nct(_) => {
                port_out(&self.dev, self.base + 5, 0x4e)?;
                let saved = port_in(&self.dev, self.base + 6)?;
                let result = (|| {
                    if self.read(0x804f)? != 0x5c || self.read(0x4f)? != 0xa3 {
                        return Err("Nuvoton identity check failed".into());
                    }
                    f(self)
                })();
                self.bank(saved)?;
                result
            }
        })
    }
}

impl Registers for Lpc {
    fn read(&self, reg: u16) -> Result<u8> {
        self.select(reg)?;
        let byte = port_in(&self.dev, self.base + 6)?;
        if matches!(self.chip, Chip::Ite(id) if id != 0x8688)
            && port_in(&self.dev, self.base + 5)? != reg as u8
        {
            return Err("ITE register selection changed".into());
        }
        Ok(byte)
    }
    fn write(&self, reg: u16, value: u8) -> Result<()> {
        if self.cpu_only && !cpu_register(self.chip, self.slot, reg) {
            return Err("Startup is restricted to primary CPU_FAN".into());
        }
        if self.chip == Chip::Ite(0x8695) {
            return Err("Auxiliary monitor is read-only".into());
        }
        self.select(reg)?;
        port_out(&self.dev, self.base + 6, value)
    }
}
fn cpu_register(chip: Chip, slot: u8, reg: u16) -> bool {
    chip == Chip::Ite(0x8696) && slot == 0 && matches!(reg, 0x15 | 0x63)
}
#[test]
fn startup_cannot_write_adjacent_headers() {
    for r in 0..=u16::MAX {
        assert_eq!(
            cpu_register(Chip::Ite(0x8696), 0, r),
            matches!(r, 0x15 | 0x63)
        );
        assert!(!cpu_register(Chip::Ite(0x8695), 1, r));
        assert!(!cpu_register(Chip::Ite(0x8696), 1, r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_other_chips_and_auxiliary_controllers() {
        for id in [0, 0xffff, 0x8695, 0x8733, 0xd592, 0xd42a] {
            assert_eq!(Chip::identify(false, id), None);
            assert_eq!(Chip::identify(true, id), None);
        }
        assert_eq!(Chip::identify(true, 0x8696), Some(Chip::Ite(0x8696)));
        assert_eq!(Chip::identify(false, 0xd802), Some(Chip::Nct(0xd802)));
    }
}
