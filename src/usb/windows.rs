use super::{Cooler, cooler, rpm};
use std::{
    fs::{File, OpenOptions},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::GUID_DEVINTERFACE_HID},
        Foundation::{ERROR_IO_PENDING, GetLastError, WAIT_OBJECT_0},
        Storage::FileSystem::{FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, ReadFile},
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Threading::WaitForSingleObject,
        },
    },
    core::w,
};

// Query only present USB devnodes. An interface on a composite device
// (&MI_nn) isn't a second physical cooler. Never expose instance serials.
fn device(s: &str) -> Option<Cooler> {
    let id = s.strip_prefix("USB\\VID_")?.split_once('\\')?.0;
    let (vid, pid) = id.split_once("&PID_")?;
    if vid.len() != 4 || pid.len() != 4 {
        return None;
    }
    cooler(
        u16::from_str_radix(vid, 16).ok()?,
        u16::from_str_radix(pid, 16).ok()?,
    )
}
fn paths(hid: bool) -> Result<Vec<u16>, ()> {
    const FLAGS: u32 = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    // The device tree can change between the size query and the copy.
    for _ in 0..3 {
        let mut size = 0;
        // SAFETY: cfgmgr32 returns character counts including terminators.
        // Both calls use identical filters and a bounded buffer of WCHARs.
        unsafe {
            let code = if hid {
                CM_Get_Device_Interface_List_SizeW(&mut size, &GUID_DEVINTERFACE_HID, null(), 0)
            } else {
                CM_Get_Device_ID_List_SizeW(&mut size, w!("USB"), FLAGS)
            };
            if code != CR_SUCCESS || !(1..=1048576).contains(&size) {
                return Err(());
            }
            let mut buf = vec![0u16; size as usize];
            let code = if hid {
                CM_Get_Device_Interface_ListW(
                    &GUID_DEVINTERFACE_HID,
                    null(),
                    buf.as_mut_ptr(),
                    size,
                    0,
                )
            } else {
                CM_Get_Device_ID_ListW(w!("USB"), buf.as_mut_ptr(), size, FLAGS)
            };
            match code {
                CR_SUCCESS => return Ok(buf),
                CR_BUFFER_SMALL => continue,
                _ => return Err(()),
            }
        }
    }
    Err(())
}
pub(super) fn detect() -> Result<Vec<Cooler>, ()> {
    Ok(paths(false)?
        .split(|&c| c == 0)
        .filter_map(|s| device(&String::from_utf16_lossy(s).to_ascii_uppercase()))
        .collect())
}

pub(super) struct Input(File);
impl Input {
    pub(super) fn open(c: Cooler) -> Option<Self> {
        if !matches!((c.vid, c.pid), (0x1e71, 0x170e | 0x2007 | 0x2014)) {
            return None;
        }
        let prefix = format!(r"\\?\hid#vid_{:04x}&pid_{:04x}", c.vid, c.pid);
        let list = paths(true).ok()?;
        let mut candidates = list
            .split(|&v| v == 0)
            .filter_map(|p| String::from_utf16(p).ok())
            .filter(|s| {
                let key = s.to_ascii_lowercase();
                let Some(tail) = key.strip_prefix(&prefix) else {
                    return false;
                };
                tail.starts_with('#')
                    || tail
                        .strip_prefix("&mi_")
                        .and_then(|v| v.split_once('#'))
                        .is_some_and(|(id, _)| {
                            id.len() == 2 && id.bytes().all(|b| b.is_ascii_hexdigit())
                        })
            });
        let path = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(path)
            .ok()
            .map(Self)
    }
    // A single outstanding read per handle. No feature/output reports,
    // exclusive access, polling commands or extra threads.
    fn report(&self, buf: &mut [u8]) -> Option<usize> {
        let h = self.0.as_raw_handle();
        let mut count = 0;
        let mut op = OVERLAPPED::default();
        // SAFETY: only this thread owns the handle. The buffer and OVERLAPPED
        // live until the operation completes, even on cancellation races.
        unsafe {
            if ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, null_mut(), &mut op) == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return None;
                }
                if WaitForSingleObject(h, 2) != WAIT_OBJECT_0 {
                    CancelIoEx(h, &op);
                }
            }
            if GetOverlappedResult(h, &op, &mut count, 1) == 0 {
                return None;
            }
        }
        Some(count as usize)
    }
    pub(super) fn read(&mut self, c: Cooler) -> Option<u32> {
        let mut buf = [0u8; 128];
        let mut last = None;
        // Drain queued input and display only the newest complete report.
        for _ in 0..8 {
            let Some(n) = self.report(&mut buf) else {
                return last;
            };
            last = rpm(c, buf.get(..n)?);
        }
        None
    }
}
#[test]
fn one_physical_usb_device_even_with_multiple_interfaces() {
    assert!(device(r"USB\VID_1B1C&PID_0C29\INSTANCE").is_some());
    for id in [
        r"USB\VID_1B1C&PID_0C29&MI_00\INSTANCE",
        r"USB\VID_1B1C&PID_0C290\S",
        r"HID\VID_1E71&PID_170E\S",
        r"USB\ROOT_HUB30\S",
    ] {
        assert_eq!(device(id), None);
    }
}
