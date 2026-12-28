//! AMD driver access. Sensor discovery uses only the PMLog snapshot. A separate
//! explicit worker session can probe the Overdrive 5 fan API.
use std::{ffi::c_void, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::*,
    },
    core::w,
};
type Context = *mut c_void;
type Alloc = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "system" fn(Alloc, i32, *mut Context) -> i32;
type Destroy = unsafe extern "system" fn(Context) -> i32;
type Count = unsafe extern "system" fn(Context, *mut i32) -> i32;
type Info = unsafe extern "system" fn(Context, *mut Adapter, i32) -> i32;
type Query = unsafe extern "system" fn(Context, i32, *mut Sensors) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    names: [u8; 512],
    present: i32,
    exists: i32,
    paths: [u8; 768],
    os_index: i32,
}
#[repr(C)]
struct Sensors {
    size: i32,
    fields: [[i32; 2]; 256],
}

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

pub struct Radeon {
    _lib: Library,
    ctx: Context,
    destroy: Destroy,
    query: Query,
    index: i32,
    identity: Option<String>,
}
impl Drop for Radeon {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.ctx);
        }
    }
}
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}
unsafe extern "system" fn allocate(bytes: i32) -> *mut c_void {
    if bytes <= 0 {
        return null_mut();
    }
    unsafe { malloc(bytes as usize) }
}

impl Radeon {
    pub fn open(bus: u32) -> Option<Self> {
        unsafe {
            let dll = LoadLibraryExW(w!("atiadlxx.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return None;
            }
            let lib = Library(dll);
            macro_rules! function {
                ($name:expr,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(dll, $name.as_ptr().cast())?,
                    )
                };
            }
            let create = function!(c"ADL2_Main_Control_Create", Create);
            let destroy = function!(c"ADL2_Main_Control_Destroy", Destroy);
            let count = function!(c"ADL2_Adapter_NumberOfAdapters_Get", Count);
            let info = function!(c"ADL2_Adapter_AdapterInfo_Get", Info);
            let query = function!(c"ADL2_New_QueryPMLogData_Get", Query);
            let mut ctx = null_mut();
            if create(allocate, 1, &mut ctx) != 0 || ctx.is_null() {
                return None;
            }
            let mut amd = Self {
                _lib: lib,
                ctx,
                destroy,
                query,
                index: 0,
                identity: None,
            };
            let mut len = 0;
            if count(ctx, &mut len) != 0 || !(1..=128).contains(&len) {
                return None;
            }
            let mut adapters = vec![std::mem::zeroed::<Adapter>(); len as usize];
            if info(
                ctx,
                adapters.as_mut_ptr(),
                size_of_val(adapters.as_slice()) as i32,
            ) != 0
            {
                return None;
            }
            for adapter in adapters {
                if adapter.bus == bus as i32
                    && adapter.index >= 0
                    && adapter.present != 0
                    && matches!(adapter.vendor, 1002 | 0x1002)
                {
                    amd.index = adapter.index;
                    if let Ok(udid) = std::ffi::CStr::from_bytes_until_nul(&adapter.udid)
                        && udid.to_bytes().len() >= 12
                    {
                        let id = udid
                            .to_bytes()
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>();
                        amd.identity = Some(format!("amd:{id}:0"));
                    }
                    return Some(amd);
                }
            }
            None
        }
    }
    pub fn soc(&self) -> Option<f64> {
        let mut data = Sensors {
            size: size_of::<Sensors>() as i32,
            fields: [[0; 2]; 256],
        };
        if unsafe { (self.query)(self.ctx, self.index, &mut data) } != 0 {
            return None;
        }
        let [supported, value] = data.fields[29]; // ADL_PMLOG_TEMPERATURE_SOC
        (supported == 1 && (1..=125).contains(&value)).then_some(value as f64)
    }
}

// https://gpuopen-librariesandsdks.github.io/adl/group__OVERDRIVE5API.html
// OD5 uses thermal controller zero. No overclock, voltage or clock functions.
type Thermal = unsafe extern "system" fn(Context, i32, i32, *mut i32) -> i32;
type DefaultSpeed = unsafe extern "system" fn(Context, i32, i32) -> i32;
struct Cooler {
    gpu: Radeon,
    get: Thermal,
    set: Thermal,
    temperature: Thermal,
    reset: DefaultSpeed,
}
use crate::{
    gpu_control::{Driver, Fan},
    worker::Result,
};
impl Radeon {
    pub fn cooler(self, name: &str, id: usize) -> Option<Fan> {
        unsafe {
            macro_rules! function {
                ($name:expr,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(self._lib.0, $name.as_ptr().cast())?,
                    )
                };
            }
            let info = function!(c"ADL2_Overdrive5_FanSpeedInfo_Get", Thermal);
            // ADLFanSpeedInfo: size, capability bits, percent and RPM limits.
            let mut data = [24, 0, 0, 0, 0, 0];
            if info(self.ctx, self.index, 0, data.as_mut_ptr()) != 0
                || data[1] & 7 != 7
                || !(0..=40).contains(&data[2])
                || data[3] != 100
            {
                return None;
            }
            let cooler = Cooler {
                get: function!(c"ADL2_Overdrive5_FanSpeed_Get", Thermal),
                set: function!(c"ADL2_Overdrive5_FanSpeed_Set", Thermal),
                temperature: function!(c"ADL2_Overdrive5_Temperature_Get", Thermal),
                reset: function!(c"ADL2_Overdrive5_FanSpeedToDefault_Set", DefaultSpeed),
                gpu: self,
            };
            Fan::probe(format!("GPU {} · {name} / fan", id + 1), cooler)
        }
    }
}
impl Cooler {
    fn call(&self, op: Thermal, data: &mut [i32]) -> Result<()> {
        if unsafe { op(self.gpu.ctx, self.gpu.index, 0, data.as_mut_ptr()) } == 0 {
            Ok(())
        } else {
            Err("AMD fan operation unavailable".into())
        }
    }
}
impl Driver for Cooler {
    fn identity(&self) -> Option<String> {
        self.gpu.identity.clone()
    }
    fn sample(&self) -> Result<(u32, u32)> {
        let mut t = [8, 0];
        let mut rpm = [16, 2, 0, 0];
        self.call(self.temperature, &mut t)?;
        self.call(self.get, &mut rpm)?;
        if rpm[1] != 2 {
            return Err("AMD RPM unavailable".into());
        }
        Ok((t[1] as u32, rpm[2] as u32))
    }
    fn target(&self) -> Result<Option<u32>> {
        let mut status = [16, 1, 0, 0];
        self.call(self.get, &mut status)?;
        if status[1] != 1 || !(0..=100).contains(&status[2]) || !matches!(status[3], 0 | 1) {
            return Err("Unknown AMD fan policy".into());
        }
        Ok((status[3] == 1).then_some(status[2] as u32))
    }
    fn set(&self, percent: u32) -> Result<()> {
        self.call(self.set, &mut [16, 1, percent as i32, 1])
    }
    fn reset(&self) -> Result<()> {
        if unsafe { (self.reset)(self.gpu.ctx, self.gpu.index, 0) } == 0 {
            Ok(())
        } else {
            Err("AMD fan reset unavailable".into())
        }
    }
}
