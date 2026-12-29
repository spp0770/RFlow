//! Synchronous PawnIO ABI. Only pinned, embedded modules and fixed calls from this crate.
//! Every module has its own handle and therefore its own slot and allowed I/O ranges.
use crate::worker::Result;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{
            GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
    },
    core::w,
};

const LOAD: u32 = (41394 << 16) | (0x821 << 2);
const CALL: u32 = (41394 << 16) | (0x841 << 2);

pub enum Module {
    Amd,
    Intel,
    Lpc,
}
pub struct Driver(OwnedHandle);

impl Driver {
    // Probe the same device as the reader without loading a module or issuing I/O.
    pub(crate) fn open() -> io::Result<Self> {
        let handle = unsafe {
            CreateFileW(
                w!("\\\\?\\GLOBALROOT\\Device\\PawnIO"),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub fn load(module: Module) -> Result<Self> {
        let bytes: &[u8] = match module {
            Module::Amd => include_bytes!("../../vendor/pawnio/AMDFamily17.bin"),
            Module::Intel => include_bytes!("../../vendor/pawnio/IntelMSR.bin"),
            Module::Lpc => include_bytes!("../../vendor/pawnio/LpcIO.bin"),
        };
        let driver = Self::open().map_err(|e| {
            format!("Cannot open PawnIO. Check the signed driver and administrator access. {e}")
        })?;
        driver
            .io(LOAD, bytes, false)
            .map_err(|e| format!("PawnIO module unavailable. {e}"))?;
        Ok(driver)
    }

    fn io(&self, code: u32, input: &[u8], read: bool) -> Result<u64> {
        let mut output = 0u64;
        let size = if read { 8 } else { 0 };
        let mut returned = 0;
        // The driver copies the input before returning. Output, when present, is one 64-bit cell.
        let ok = unsafe {
            DeviceIoControl(
                self.0.as_raw_handle(),
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                if read {
                    (&raw mut output).cast()
                } else {
                    null_mut()
                },
                size,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        if returned != size {
            return Err("Incomplete PawnIO reply".into());
        }
        Ok(output)
    }

    fn execute(&self, name: &'static str, args: &[u64], read: bool) -> Result<u64> {
        let mut bytes = [0; 48];
        let packet = encode(&mut bytes, name, args)?;
        self.io(CALL, packet, read)
            .map_err(|e| format!("PawnIO {name} failed. {e}"))
    }
    pub fn read(&self, name: &'static str, register: u64) -> Result<u64> {
        self.execute(name, &[register], true)
    }
    pub fn send(&self, name: &'static str, args: &[u64]) -> Result<()> {
        self.execute(name, args, false).map(|_| ())
    }
}

fn encode<'a>(buf: &'a mut [u8; 48], name: &str, args: &[u64]) -> Result<&'a [u8]> {
    if name.len() >= 32 || args.len() > 2 {
        return Err("Invalid PawnIO command".into());
    }
    buf[..32].fill(0);
    buf[..name.len()].copy_from_slice(name.as_bytes());
    for (dst, arg) in buf[32..].as_chunks_mut::<8>().0.iter_mut().zip(args) {
        dst.copy_from_slice(&arg.to_le_bytes());
    }
    Ok(&buf[..32 + 8 * args.len()])
}

pub enum Bus {
    Pci,
    Isa,
}
pub struct Lock(OwnedHandle);
impl Lock {
    pub fn new(bus: Bus) -> Result<Self> {
        let name = match bus {
            Bus::Pci => w!("Global\\Access_PCI"),
            Bus::Isa => w!("Global\\Access_ISABUS.HTP.Method"),
        };
        let h = unsafe { CreateMutexW(null(), 0, name) };
        if h.is_null() {
            return Err("Hardware bus lock unavailable".into());
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(h) }))
    }
    pub fn with<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        // Keep ownership on this thread. Release even after an I/O error.
        let h = self.0.as_raw_handle();
        // A brief sensor scan can hold the ISA/PCI mutex. Retry only
        // acquisition, never an operation which might have written a PWM.
        let mut status = unsafe { WaitForSingleObject(h, 250) };
        if status == windows_sys::Win32::Foundation::WAIT_TIMEOUT {
            status = unsafe { WaitForSingleObject(h, 150) };
        }
        match status {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                let result = f();
                unsafe {
                    ReleaseMutex(h);
                }
                result
            }
            _ => Err("Hardware bus busy. Close other hardware tools.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_layout() {
        let mut buf = [0xff; 48];
        let p = encode(&mut buf, "ioctl_read_smn", &[0x59800]).unwrap();
        assert_eq!(p.len(), 40);
        assert_eq!(&p[0..15], b"ioctl_read_smn\0");
        assert!(p[15..32].iter().all(|v| *v == 0));
        assert_eq!(&p[32..], &[0, 0x98, 5, 0, 0, 0, 0, 0]);
        assert_eq!(encode(&mut buf, "ioctl_find_bars", &[]).unwrap().len(), 32);
        assert_eq!(
            encode(&mut buf, "ioctl_pio_outb", &[0x2e, 0x87])
                .unwrap()
                .len(),
            48
        );
        assert!(encode(&mut buf, &"a".repeat(32), &[]).is_err());
        assert!(encode(&mut buf, "test", &[0, 0, 0]).is_err());
    }
}
