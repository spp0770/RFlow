//! Optional, read-only NVAPI queries. Driver versions can omit or reject these
//! extended interfaces. Keep WDDM as the independent core temperature source.
use std::{collections::HashSet, ffi::c_void, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::*,
    },
    core::w,
};

type Handle = *mut c_void;
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;
type Enum = unsafe extern "C" fn(*mut Handle, *mut u32) -> i32;
type Bus = unsafe extern "C" fn(Handle, *mut u32) -> i32;
type Read<T> = unsafe extern "C" fn(Handle, *mut T) -> i32;

#[repr(C)]
#[derive(Default)]
struct Thermal {
    version: u32,
    mask: u32,
    reserved: [u32; 8],
    temps: [i32; 32],
}
#[repr(C)]
#[derive(Default)]
struct Usage {
    version: u32,
    flags: u32,
    domains: [[u32; 2]; 8],
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Item {
    id: u32,
    rpm: u32,
    min: u32,
    max: u32,
    duty: u32,
    reserved: [u32; 8],
}
#[repr(C)]
#[derive(Default)]
struct Coolers {
    version: u32,
    count: u32,
    reserved: [u64; 4],
    items: [Item; 32],
}

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

pub struct Nvidia {
    _lib: Library,
    handle: Handle,
    unload: Lifecycle,
    fans: Option<Read<Coolers>>,
    temps: Option<Read<Thermal>>,
    usage: Option<Read<Usage>>,
    mask: u32,
    hot: Option<usize>,
    junction: Option<usize>,
}
impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.unload)();
        }
    }
}

fn version<T>(n: u32) -> u32 {
    (n << 16) | size_of::<T>() as u32
}
fn temperature(raw: i32) -> Option<f64> {
    let c = raw as f64 / 256.;
    (1.0..=130.).contains(&c).then_some(c)
}
fn layout(name: &str) -> (Option<usize>, Option<usize>) {
    if name.contains("RTX 50") {
        (None, Some(2))
    } else if name.contains("RTX 40") {
        (Some(1), Some(7))
    } else if name.contains("RTX 30") {
        (Some(1), Some(9))
    } else {
        (None, None)
    }
}
impl Nvidia {
    pub fn open(bus: u32, name: &str) -> Option<Self> {
        // Resolve only the fixed query IDs below. No cooler control or policy functions.
        unsafe {
            let dll = LoadLibraryExW(w!("nvapi64.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return None;
            }
            let lib = Library(dll);
            let query = std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(
                GetProcAddress(dll, c"nvapi_QueryInterface".as_ptr().cast())?,
            );
            macro_rules! function {
                ($id:expr,$ty:ty) => {
                    std::mem::transmute::<*const c_void, Option<$ty>>(query($id))
                };
            }
            let init = function!(0x0150e828, Lifecycle)?;
            let unload = function!(0xd22bdd7e, Lifecycle)?;
            if init() != 0 {
                return None;
            }
            let (hot, junction) = layout(name);
            let mut nv = Self {
                _lib: lib,
                handle: null_mut(),
                unload,
                hot,
                junction,
                fans: function!(0x35aed5e8, Read<Coolers>),
                temps: function!(0x65fe3aad, Read<Thermal>),
                usage: function!(0x60ded2ed, Read<Usage>),
                mask: 0,
            };
            let list = function!(0xe5ac921f, Enum)?;
            let get_bus = function!(0x1be0b8e5, Bus)?;
            let mut cards = [null_mut(); 64];
            let mut count = 0;
            if list(cards.as_mut_ptr(), &mut count) != 0 {
                return None;
            }
            for &handle in cards.get(..count as usize)? {
                let mut id = 0;
                if !handle.is_null() && get_bus(handle, &mut id) == 0 && id == bus {
                    if !nv.handle.is_null() {
                        return None;
                    }
                    nv.handle = handle;
                }
            }
            if nv.handle.is_null() {
                return None;
            }
            if nv.junction.is_some() {
                // Older drivers require exactly the supported mask of contiguous bits.
                for bit in 0..32 {
                    if nv.thermal(1 << bit).is_none() {
                        break;
                    }
                    nv.mask |= 1 << bit;
                }
            }
            Some(nv)
        }
    }
    fn thermal(&self, mask: u32) -> Option<Thermal> {
        let mut data = Thermal {
            version: version::<Thermal>(2),
            mask,
            ..Default::default()
        };
        (unsafe { self.temps?(self.handle, &mut data) } == 0).then_some(data)
    }
    pub fn temperatures(&self) -> [Option<f64>; 2] {
        let Some(data) = (self.mask != 0).then(|| self.thermal(self.mask)).flatten() else {
            return [None; 2];
        };
        [self.hot, self.junction].map(|idx| temperature(data.temps[idx?]))
    }
    pub fn load(&self) -> Option<f64> {
        let mut data = Usage {
            version: version::<Usage>(1),
            ..Default::default()
        };
        if unsafe { self.usage?(self.handle, &mut data) } != 0 {
            return None;
        }
        let [present, value] = data.domains[0];
        (present & 1 != 0 && value <= 100).then_some(value as f64)
    }
    pub fn readings(&self) -> Option<Readings> {
        let mut data = Coolers {
            version: version::<Coolers>(1),
            ..Default::default()
        };
        if unsafe { self.fans?(self.handle, &mut data) } != 0 || !(1..=32).contains(&data.count) {
            return None;
        }
        Some(Readings(data))
    }
}
pub struct Readings(Coolers);
impl Readings {
    pub fn ids(&self) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut ids = vec![];
        for item in &self.0.items[..self.0.count as usize] {
            if !seen.insert(item.id) {
                return vec![];
            }
            ids.push(item.id);
        }
        ids.sort_unstable();
        ids
    }
    pub fn get(&self, id: u32) -> Option<(u32, Option<u32>)> {
        let mut matches = self.0.items[..self.0.count as usize]
            .iter()
            .filter(|item| item.id == id);
        let item = matches.next()?;
        if matches.next().is_some() || item.rpm > 30000 {
            return None;
        }
        Some((item.rpm, (item.duty <= 100).then_some(item.duty)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abi_and_sensor_layout() {
        assert_eq!(size_of::<Thermal>(), 168);
        assert_eq!(size_of::<Coolers>(), 1704);
        assert_eq!(size_of::<Usage>(), 72);
        assert_eq!(layout("NVIDIA GeForce RTX 3080"), (Some(1), Some(9)));
        assert_eq!(layout("NVIDIA GeForce RTX 5090"), (None, Some(2)));
        assert_eq!(temperature(17920), Some(70.));
        assert_eq!(temperature(0), None);
    }
    #[test]
    fn persistent_fan_ids() {
        let mut data = Coolers {
            count: 2,
            ..Default::default()
        };
        data.items[0].id = 2;
        data.items[0].rpm = 974;
        data.items[1].id = 1;
        let mut fans = Readings(data);
        assert_eq!(fans.ids(), [1, 2]);
        assert_eq!(fans.get(2), Some((974, Some(0))));
        fans.0.items[1].id = 2;
        assert!(fans.ids().is_empty());
        assert_eq!(fans.get(2), None);
    }
}
