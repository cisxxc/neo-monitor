//! NVIDIA sensors: NVML for the documented values, NVAPI for memory temperature.

use crate::logic::{decode_vram_temp, vram_slot};
use crate::win::Library;
use std::ffi::{c_char, c_void};
use std::mem::transmute;

type Dev = *mut c_void;
type GetU32 = unsafe extern "C" fn(Dev, *mut u32) -> i32;
type GetU32By = unsafe extern "C" fn(Dev, u32, *mut u32) -> i32;

#[repr(C)]
struct PciInfo {
    legacy_id: [u8; 16],
    domain: u32,
    bus: u32,
    rest: [u32; 3],
    id: [u8; 32],
}

/// Finds a function in the DLL and gives it a type. Missing functions become None.
macro_rules! find {
    ($lib:expr, $name:literal, $ty:ty) => {
        $lib.find(concat!($name, "\0").as_bytes()).map(|p| unsafe { transmute::<*mut c_void, $ty>(p) })
    };
}

fn read(f: Option<GetU32>, dev: Dev) -> Option<u32> {
    let mut v = 0;
    (unsafe { f?(dev, &mut v) } == 0).then_some(v)
}
fn read_by(f: Option<GetU32By>, dev: Dev, which: u32) -> Option<u32> {
    let mut v = 0;
    (unsafe { f?(dev, which, &mut v) } == 0).then_some(v)
}

pub struct Gpu {
    dev: Dev,
    utilisation: Option<unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32>,
    temperature: Option<GetU32By>,
    temperature_v: Option<unsafe extern "C" fn(Dev, *mut [u32; 3]) -> i32>,
    power: Option<GetU32>,
    vram: Result<Vram, String>,
    pub max_watts: Option<f32>,
    pub max_temp: Option<f32>,
    _nvml: Library,
}

impl Gpu {
    /// Picks the NVIDIA card with the most memory. Built-in AMD or Intel graphics never appear here.
    pub fn new() -> Result<Gpu, String> {
        let lib = Library::system("nvml.dll").ok_or("NVIDIA driver not found")?;
        let init = find!(lib, "nvmlInit_v2", unsafe extern "C" fn() -> i32).ok_or("NVML is too old")?;
        let err = unsafe { init() };
        if err != 0 {
            return Err(format!("NVML did not start (error {err})"));
        }
        let count_fn = find!(lib, "nvmlDeviceGetCount_v2", unsafe extern "C" fn(*mut u32) -> i32);
        let handle_fn = find!(lib, "nvmlDeviceGetHandleByIndex_v2", unsafe extern "C" fn(u32, *mut Dev) -> i32);
        let name_fn = find!(lib, "nvmlDeviceGetName", unsafe extern "C" fn(Dev, *mut c_char, u32) -> i32);
        let memory_fn = find!(lib, "nvmlDeviceGetMemoryInfo", unsafe extern "C" fn(Dev, *mut [u64; 3]) -> i32);
        let (count_fn, handle_fn) = count_fn.zip(handle_fn).ok_or("NVML is too old")?;

        let mut count = 0;
        unsafe { count_fn(&mut count) };
        let mut cards: Vec<(u64, String, Dev)> = Vec::new();
        for i in 0..count {
            let mut dev = std::ptr::null_mut();
            if unsafe { handle_fn(i, &mut dev) } != 0 {
                continue;
            }
            let mut text = [0u8; 96];
            if let Some(f) = name_fn {
                unsafe { f(dev, text.as_mut_ptr().cast(), 96) };
            }
            let end = text.iter().position(|b| *b == 0).unwrap_or(96);
            let mut mem = [0u64; 3];
            if let Some(f) = memory_fn {
                unsafe { f(dev, &mut mem) };
            }
            cards.push((mem[0], String::from_utf8_lossy(&text[..end]).into_owned(), dev));
        }
        cards.sort_by_key(|c| std::cmp::Reverse(c.0));
        let (_, name, dev) = cards.into_iter().next().ok_or("no NVIDIA card found")?;
        let limit = read(find!(lib, "nvmlDeviceGetEnforcedPowerLimit", GetU32), dev);
        let default = read(find!(lib, "nvmlDeviceGetPowerManagementDefaultLimit", GetU32), dev);
        let watts = |mw: u32| mw as f32 / 1000.0;
        let max_watts = limit.or(default).map(watts).filter(|w| (10.0..=2000.0).contains(w));

        let architecture = read(find!(lib, "nvmlDeviceGetArchitecture", GetU32), dev).unwrap_or(0);
        let mut bus = None;
        if let Some(f) = find!(lib, "nvmlDeviceGetPciInfo_v3", unsafe extern "C" fn(Dev, *mut PciInfo) -> i32) {
            let mut info = PciInfo { legacy_id: [0; 16], domain: 0, bus: 0, rest: [0; 3], id: [0; 32] };
            if unsafe { f(dev, &mut info) } == 0 {
                bus = Some(info.bus);
            }
        }
        let vram = Vram::new(bus, vram_slot(architecture, &name));

        let mut gpu = Gpu {
            dev,
            utilisation: find!(lib, "nvmlDeviceGetUtilizationRates", unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32),
            temperature: find!(lib, "nvmlDeviceGetTemperature", GetU32By),
            temperature_v: find!(lib, "nvmlDeviceGetTemperatureV", unsafe extern "C" fn(Dev, *mut [u32; 3]) -> i32),
            power: find!(lib, "nvmlDeviceGetPowerUsage", GetU32),
            vram,
            max_watts,
            max_temp: None,
            _nvml: lib,
        };
        gpu.find_max_temp();
        Ok(gpu)
    }

    fn find_max_temp(&mut self) {
        let plausible = |t: &f32| (60.0..=120.0).contains(t);
        // 3 = "GPU max operating" threshold. Newer cards may report only the headroom instead.
        let threshold = read_by(find!(self._nvml, "nvmlDeviceGetTemperatureThreshold", GetU32By), self.dev, 3)
            .map(|t| t as i32 as f32);
        let mut margin = None;
        if let Some(f) = find!(self._nvml, "nvmlDeviceGetMarginTemperature", unsafe extern "C" fn(Dev, *mut [u32; 2]) -> i32) {
            let mut m = [8 | 1 << 24, 0];
            if unsafe { f(self.dev, &mut m) } == 0 {
                margin = Some(m[1] as i32 as f32);
            }
        }
        let from_margin = margin.zip(self.temperature()).map(|(m, t)| m + t);
        self.max_temp = threshold.filter(plausible).or(from_margin.filter(plausible));
    }

    pub fn usage(&self) -> Option<f32> {
        let mut v = [0; 2];
        (unsafe { self.utilisation?(self.dev, &mut v) } == 0).then_some(v[0] as f32)
    }

    pub fn temperature(&self) -> Option<f32> {
        if let Some(t) = read_by(self.temperature, self.dev, 0) {
            return Some(t as f32);
        }
        let mut v = [12 | 1 << 24, 0, 0];
        (unsafe { self.temperature_v?(self.dev, &mut v) } == 0).then_some(v[2] as i32 as f32)
    }

    pub fn power(&self) -> Option<f32> {
        read(self.power, self.dev).map(|mw| mw as f32 / 1000.0)
    }

    pub fn vram_temperature(&self) -> Result<f32, String> {
        self.vram.as_ref().map_err(Clone::clone)?.read()
    }
}

#[repr(C)]
struct ThermalSensors {
    version: u32,
    mask: u32,
    reserved: [i32; 8],
    temps: [i32; 32],
}
type ThermalFn = unsafe extern "C" fn(Dev, *mut ThermalSensors) -> i32;

struct Vram {
    gpu: Dev,
    get: ThermalFn,
    mask: u32,
    slot: usize,
    _nvapi: Library,
}

impl Vram {
    fn new(bus: Option<u32>, slot: usize) -> Result<Vram, String> {
        let lib = Library::system("nvapi64.dll").ok_or("nvapi64.dll not found")?;
        let query = find!(lib, "nvapi_QueryInterface", unsafe extern "C" fn(u32) -> *mut c_void)
            .ok_or("NVAPI entry point missing")?;
        let get = |id: u32| {
            let p = unsafe { query(id) };
            (!p.is_null()).then_some(p).ok_or(format!("NVAPI call {id:#010x} missing"))
        };
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = transmute(get(0x0150_E828)?);
            let list: unsafe extern "C" fn(*mut [Dev; 64], *mut u32) -> i32 = transmute(get(0xE5AC_921F)?);
            let bus_id: GetU32 = transmute(get(0x1BE0_B8E5)?);
            let thermal: ThermalFn = transmute(get(0x65FE_3AAD)?);
            if init() != 0 {
                return Err("NVAPI did not start".into());
            }
            let mut gpus = [std::ptr::null_mut(); 64];
            let mut count = 0;
            if list(&mut gpus, &mut count) != 0 || count == 0 {
                return Err("NVAPI found no card".into());
            }
            let gpus = &gpus[..(count as usize).min(64)];
            // NVML and NVAPI may list cards in a different order, so match by PCI bus.
            let gpu = match (gpus, bus) {
                ([only], _) => *only,
                (many, Some(b)) => *many
                    .iter()
                    .find(|g| read(Some(bus_id), **g) == Some(b))
                    .ok_or("NVAPI and NVML disagree about the card")?,
                _ => return Err("could not match the card in NVAPI".into()),
            };
            let mut v = Vram { gpu, get: thermal, mask: 0, slot, _nvapi: lib };
            // The driver accepts one bit per sensor; collect them until it says no.
            for bit in 0..32 {
                if v.sample(1 << bit).is_none() {
                    break;
                }
                v.mask |= 1 << bit;
            }
            if v.mask == 0 {
                return Err("the driver rejected the thermal call".into());
            }
            Ok(v)
        }
    }

    fn sample(&self, mask: u32) -> Option<[i32; 32]> {
        let mut s = ThermalSensors {
            version: std::mem::size_of::<ThermalSensors>() as u32 | 2 << 16,
            mask,
            reserved: [0; 8],
            temps: [0; 32],
        };
        (unsafe { (self.get)(self.gpu, &mut s) } == 0).then_some(s.temps)
    }

    fn read(&self) -> Result<f32, String> {
        let temps = self.sample(self.mask).ok_or("the driver rejected the thermal call")?;
        let raw = temps[self.slot];
        decode_vram_temp(raw).ok_or(format!("implausible raw value {raw}"))
    }
}
