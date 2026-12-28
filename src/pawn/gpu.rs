//! Read-only WDDM telemetry. Match optional driver extensions by PCI bus.
use super::nvidia::Nvidia;
use crate::worker::Result;
use windows_sys::Wdk::Graphics::Direct3D::*;

pub struct Gpu {
    handle: u32,
    pub name: String,
    pub nvidia: Option<Nvidia>,
    pub bus: Option<u32>,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
                hAdapter: self.handle,
            });
        }
    }
}

impl Gpu {
    pub fn discover() -> Vec<Self> {
        let mut info = [D3DKMT_ADAPTERINFO::default(); MAX_ENUM_ADAPTERS as usize];
        let mut list = D3DKMT_ENUMADAPTERS2 {
            NumAdapters: info.len() as u32,
            pAdapters: info.as_mut_ptr(),
        };
        if unsafe { D3DKMTEnumAdapters2(&mut list) } < 0 {
            return vec![];
        }
        let mut gpus = vec![];
        for item in info.into_iter().take(list.NumAdapters as usize) {
            let mut gpu = Self {
                handle: item.hAdapter,
                name: String::new(),
                nvidia: None,
                bus: None,
            };
            if gpu.sample().is_err() {
                continue;
            }
            let mut reg = D3DKMT_ADAPTERREGISTRYINFO::default();
            let mut query = D3DKMT_QUERYADAPTERINFO {
                hAdapter: gpu.handle,
                Type: KMTQAITYPE_ADAPTERREGISTRYINFO,
                pPrivateDriverData: (&raw mut reg).cast(),
                PrivateDriverDataSize: size_of_val(&reg) as u32,
            };
            if unsafe { D3DKMTQueryAdapterInfo(&mut query) } >= 0 {
                let end = reg
                    .AdapterString
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(reg.AdapterString.len());
                gpu.name = String::from_utf16_lossy(&reg.AdapterString[..end])
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            if gpu.name.is_empty() {
                gpu.name = format!("WDDM GPU {}", gpus.len() + 1);
            }
            let mut address = D3DKMT_ADAPTERADDRESS::default();
            let mut query = D3DKMT_QUERYADAPTERINFO {
                hAdapter: gpu.handle,
                Type: KMTQAITYPE_ADAPTERADDRESS,
                pPrivateDriverData: (&raw mut address).cast(),
                PrivateDriverDataSize: size_of_val(&address) as u32,
            };
            if unsafe { D3DKMTQueryAdapterInfo(&mut query) } >= 0 {
                gpu.bus = Some(address.BusNumber);
                if gpu.name.to_ascii_uppercase().contains("NVIDIA") {
                    gpu.nvidia = Nvidia::open(address.BusNumber, &gpu.name);
                }
            }
            gpus.push(gpu);
        }
        gpus
    }

    pub fn radeon(&self) -> Option<super::radeon::Radeon> {
        if self.name.to_ascii_uppercase().contains("RADEON") {
            super::radeon::Radeon::open(self.bus?)
        } else {
            None
        }
    }

    pub fn sample(&self) -> Result<(u32, u32)> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of_val(&data) as u32,
        };
        // WDDM reports tenths of a degree. Missing telemetry must never read as a cool GPU.
        if unsafe { D3DKMTQueryAdapterInfo(&mut query) } < 0
            || !(100..=1150).contains(&data.Temperature)
        {
            return Err("GPU temperature unavailable. Rescan or use CPU mode.".into());
        }
        Ok((
            data.Temperature * 100,
            if data.FanRPM <= 30000 { data.FanRPM } else { 0 },
        ))
    }
}
