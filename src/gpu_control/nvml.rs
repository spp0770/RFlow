//! NVML is optional. Load the system driver at scan time, never an app-local DLL.
//! https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html
use super::{Driver, Fan, Result};
use std::{
    ffi::{CStr, c_void},
    ptr::null_mut,
    rc::Rc,
};
type Device = *mut c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Name = unsafe extern "C" fn(Device, *mut u8, u32) -> i32;
type Number = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Read = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Range = unsafe extern "C" fn(Device, *mut u32, *mut u32) -> i32;
type Reset = unsafe extern "C" fn(Device, u32) -> i32;
type Set = unsafe extern "C" fn(Device, u32, u32) -> i32;

struct Library(*mut c_void);
#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::{
        Win32::{Foundation::FreeLibrary, System::LibraryLoader::*},
        core::w,
    };
    impl Library {
        pub fn open() -> Option<Self> {
            unsafe {
                let h = LoadLibraryExW(w!("nvml.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                (!h.is_null()).then(|| Self(h))
            }
        }
        pub fn get(&self, s: &CStr) -> Option<*mut c_void> {
            unsafe { Some(GetProcAddress(self.0, s.as_ptr().cast())? as *mut c_void) }
        }
    }
    impl Drop for Library {
        fn drop(&mut self) {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(name: *const i8, flags: i32) -> *mut c_void;
        fn dlsym(lib: *mut c_void, name: *const i8) -> *mut c_void;
        fn dlclose(lib: *mut c_void) -> i32;
    }
    impl Library {
        pub fn open() -> Option<Self> {
            for path in [
                c"/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
                c"/usr/lib/aarch64-linux-gnu/libnvidia-ml.so.1",
                c"/usr/lib64/libnvidia-ml.so.1",
                c"/usr/lib/libnvidia-ml.so.1",
                c"/usr/lib64/nvidia/libnvidia-ml.so.1",
                c"/usr/lib/nvidia/libnvidia-ml.so.1",
            ] {
                let h = unsafe { dlopen(path.as_ptr().cast(), 2) };
                if !h.is_null() {
                    return Some(Self(h));
                }
            }
            None
        }
        pub fn get(&self, s: &CStr) -> Option<*mut c_void> {
            let p = unsafe { dlsym(self.0, s.as_ptr().cast()) };
            (!p.is_null()).then_some(p)
        }
    }
    impl Drop for Library {
        fn drop(&mut self) {
            unsafe {
                dlclose(self.0);
            }
        }
    }
}
struct Api {
    _lib: Library,
    initialized: bool,
    shutdown: Lifecycle,
    count: Count,
    by_index: ByIndex,
    name: Name,
    #[cfg(windows)]
    uuid: Option<Name>,
    fans: Number,
    limits: Range,
    temp: Read,
    rpm: Number,
    policy: Read,
    target: Read,
    reset: Reset,
    set: Set,
}
impl Api {
    fn open() -> Option<Rc<Self>> {
        let lib = Library::open()?;
        macro_rules! sym {
            ($name:expr,$ty:ty) => {
                unsafe { std::mem::transmute::<*mut c_void, $ty>(lib.get($name)?) }
            };
        }
        let init = sym!(c"nvmlInit_v2", Lifecycle);
        let mut api = Self {
            initialized: false,
            shutdown: sym!(c"nvmlShutdown", Lifecycle),
            count: sym!(c"nvmlDeviceGetCount_v2", Count),
            by_index: sym!(c"nvmlDeviceGetHandleByIndex_v2", ByIndex),
            name: sym!(c"nvmlDeviceGetName", Name),
            #[cfg(windows)]
            uuid: lib
                .get(c"nvmlDeviceGetUUID")
                .map(|p| unsafe { std::mem::transmute::<*mut c_void, Name>(p) }),
            fans: sym!(c"nvmlDeviceGetNumFans", Number),
            limits: sym!(c"nvmlDeviceGetMinMaxFanSpeed", Range),
            temp: sym!(c"nvmlDeviceGetTemperature", Read),
            rpm: sym!(c"nvmlDeviceGetFanSpeedRPM", Number),
            policy: sym!(c"nvmlDeviceGetFanControlPolicy_v2", Read),
            target: sym!(c"nvmlDeviceGetTargetFanSpeed", Read),
            reset: sym!(c"nvmlDeviceSetDefaultFanSpeed_v2", Reset),
            set: sym!(c"nvmlDeviceSetFanSpeed_v2", Set),
            _lib: lib,
        };
        if unsafe { init() } != 0 {
            return None;
        }
        api.initialized = true;
        Some(Rc::new(api))
    }
}
impl Drop for Api {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                (self.shutdown)();
            }
        }
    }
}
struct Cooler {
    api: Rc<Api>,
    limits: super::Nvidia,
    device: Device,
    id: u32,
}
fn checked(status: i32) -> Result<()> {
    match status {
        0 => Ok(()),
        4 => Err("NVIDIA requires additional permissions for fan control.".into()),
        _ => Err(format!("NVIDIA fan operation unavailable ({status}).")),
    }
}
impl Driver for Cooler {
    fn nvidia(&self) -> Option<super::Nvidia> {
        Some(self.limits)
    }
    #[cfg(windows)]
    fn identity(&self) -> Option<String> {
        let mut buf = [0u8; 96];
        if unsafe { self.api.uuid?(self.device, buf.as_mut_ptr(), buf.len() as u32) } != 0 {
            return None;
        }
        let id = CStr::from_bytes_until_nul(&buf).ok()?.to_str().ok()?;
        if !id.starts_with("GPU-")
            || id.len() < 20
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
        Some(format!("nv:{id}:{}", self.id))
    }
    fn sample(&self) -> Result<(u32, u32)> {
        let mut t = 0;
        // nvmlFanSpeedInfo_v1_t: size | revision<<24, fan index, measured RPM.
        let mut info = [(1u32 << 24) | 12, self.id, 0];
        unsafe {
            checked((self.api.temp)(self.device, 0, &mut t))?;
            checked((self.api.rpm)(self.device, info.as_mut_ptr()))?;
        }
        if !(10..=115).contains(&t) || info[1] != self.id {
            return Err("Invalid GPU telemetry".into());
        }
        Ok((t * 1000, info[2]))
    }
    fn target(&self) -> Result<Option<u32>> {
        let (mut policy, mut duty) = (u32::MAX, 0);
        unsafe {
            checked((self.api.policy)(self.device, self.id, &mut policy))?;
            checked((self.api.target)(self.device, self.id, &mut duty))?;
        }
        match policy {
            0 => Ok(None),
            1 if duty <= 100 => Ok(Some(duty)),
            _ => Err("Unknown NVIDIA fan mode".into()),
        }
    }
    fn set(&self, percent: u32) -> Result<()> {
        checked(unsafe { (self.api.set)(self.device, self.id, percent) })
    }
    fn reset(&self) -> Result<()> {
        checked(unsafe { (self.api.reset)(self.device, self.id) })
    }
}
pub fn discover() -> Vec<Fan> {
    let mut list = Vec::new();
    let Some(api) = Api::open() else { return list };
    unsafe {
        let mut count = 0;
        if (api.count)(&mut count) != 0 || count > 32 {
            return list;
        }
        for i in 0..count {
            let mut device = null_mut();
            let (mut min, mut max, mut fans) = (0, 0, 0);
            let mut name = [0u8; 128];
            if (api.by_index)(i, &mut device) != 0
                || device.is_null()
                || (api.fans)(device, &mut fans) != 0
                || !(1..=8).contains(&fans)
                || (api.limits)(device, &mut min, &mut max) != 0
                || min > 40
                || max != 100
                || (api.name)(device, name.as_mut_ptr(), name.len() as u32) != 0
            {
                continue;
            }
            let Some(name) = CStr::from_bytes_until_nul(&name)
                .ok()
                .and_then(|n| n.to_str().ok())
            else {
                continue;
            };
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            let label = if count == 1 {
                name
            } else {
                format!("GPU {} · {name}", i + 1)
            };
            for id in 0..fans {
                if let Some(fan) = Fan::probe(
                    format!("{label} / fan {}", id + 1),
                    Cooler {
                        api: api.clone(),
                        limits: super::Nvidia {
                            card: i,
                            minimum: (min as u8).max(rflow::NVIDIA_MIN_DUTY),
                        },
                        device,
                        id,
                    },
                ) {
                    list.push(fan)
                }
            }
        }
    }
    list
}
