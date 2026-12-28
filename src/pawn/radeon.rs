//! Optional AMD display driver sensor query. Request only the current PMLog
//! snapshot. Do not start a logging service, tune clocks or change fan control.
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
                if adapter.bus == bus as i32 && adapter.index >= 0 {
                    amd.index = adapter.index;
                    if amd.soc().is_some() {
                        return Some(amd);
                    }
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
