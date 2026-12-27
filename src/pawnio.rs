//! Talks to the PawnIO driver. See `zen::Read` for the full list of requests.

use crate::win::{Device, PciLock};
use crate::zen::{Driver, Read};

const LOAD: u32 = 41394 << 16 | 0x821 << 2;
const EXECUTE: u32 = 41394 << 16 | 0x841 << 2;

// Official signed modules, release 0.2.11. The driver refuses unsigned ones.
static AMD_FAMILY_17: &[u8] = include_bytes!("../modules/AMDFamily17.bin");
static RYZEN_SMU: &[u8] = include_bytes!("../modules/RyzenSMU.bin");

struct Module(Device);

impl Module {
    fn load(binary: &[u8]) -> Result<Module, String> {
        let device = Device::open(r"\\?\GLOBALROOT\Device\PawnIO").map_err(|e| match e {
            2 | 3 => "PawnIO is not installed or not running (get it from pawnio.eu)".to_string(),
            5 => "PawnIO needs administrator rights".to_string(),
            e => format!("could not open PawnIO (Windows error {e})"),
        })?;
        device
            .control(LOAD, binary, &mut [])
            .map_err(|e| format!("PawnIO refused the module (Windows error {e}); try updating PawnIO"))?;
        Ok(Module(device))
    }

    fn call(&self, name: &str, input: &[u64], outputs: usize) -> Result<Vec<u64>, String> {
        let mut request = [0u8; 32 + 7 * 8]; // 32-byte name, then up to 7 numbers
        request[..name.len()].copy_from_slice(name.as_bytes());
        for (slot, v) in request[32..].chunks_exact_mut(8).zip(input) {
            slot.copy_from_slice(&v.to_le_bytes());
        }
        let mut out = vec![0u64; outputs];
        let bytes = self
            .0
            .control(EXECUTE, &request[..32 + input.len() * 8], &mut out)
            .map_err(|e| format!("{name} failed (Windows error {e})"))?;
        if bytes < outputs * 8 {
            return Err(format!("{name} returned {bytes} bytes, expected {}", outputs * 8));
        }
        Ok(out)
    }
}

pub struct PawnIo {
    cpu: Module,
    /// Only loaded while reading limits, at startup and after sleep.
    smu: Option<Module>,
    lock: PciLock,
}

impl PawnIo {
    pub fn new() -> Result<PawnIo, String> {
        Ok(PawnIo {
            cpu: Module::load(AMD_FAMILY_17)?,
            smu: None,
            lock: PciLock::new().map_err(|e| format!("could not open the shared PCI lock (Windows error {e})"))?,
        })
    }
}

impl Driver for PawnIo {
    fn read(&mut self, what: Read) -> Result<Vec<u64>, String> {
        // Energy counters are plain CPU registers and don't need the lock.
        match what {
            Read::PowerUnit => return self.cpu.call("ioctl_read_msr", &[0xC001_0299], 1),
            Read::Close => {
                self.smu = None;
                return Ok(vec![]);
            }
            Read::PackageEnergy => return self.cpu.call("ioctl_read_msr", &[0xC001_029B], 1),
            _ => {}
        }
        if what == Read::TableVersion {
            self.smu = Some(Module::load(RYZEN_SMU)?);
        }
        // Live readings give up quickly; the one-off startup reads can wait longer.
        let patience = if what == Read::Temperature { 50 } else { 2000 };
        let _guard = self.lock.take(patience).ok_or("another monitor is using the sensor bus")?;
        let smu = || self.smu.as_ref().ok_or("the power table was not opened".to_string());
        match what {
            Read::Temperature => self.cpu.call("ioctl_read_smn", &[0x0005_9800], 1),
            Read::TableVersion => smu()?.call("ioctl_resolve_pm_table", &[], 2),
            Read::TableRefresh => smu()?.call("ioctl_update_pm_table", &[], 0),
            Read::Table => smu()?.call("ioctl_read_pm_table", &[], 14),
            Read::Close | Read::PowerUnit | Read::PackageEnergy => unreachable!(),
        }
    }
}
