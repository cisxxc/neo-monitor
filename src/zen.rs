//! AMD Zen CPU sensors, through two signed PawnIO modules.
//!
//! The only PawnIO functions this program can call are the ones listed in `Read`.
//! None of them changes a CPU setting.

use crate::logic::*;

/// The complete list of driver requests this program makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Read {
    /// AMDFamily17: CPU temperature register.
    Temperature,
    /// AMDFamily17: size of one energy counter step.
    PowerUnit,
    /// AMDFamily17: package energy counter.
    PackageEnergy,
    /// RyzenSMU: find the power table and its version.
    TableVersion,
    /// RyzenSMU: ask the CPU to refresh its power table.
    TableRefresh,
    /// RyzenSMU: first 28 values of the power table.
    Table,
    /// Not a hardware request: unloads RyzenSMU once the limits have been read.
    Close,
}

/// Something that can answer those requests: the real driver, or a fake one in tests.
pub trait Driver {
    fn read(&mut self, what: Read) -> Result<Vec<u64>, String>;
}

pub struct Zen<D: Driver> {
    driver: D,
    unit: Option<f64>,
    meter: EnergyMeter,
}

impl<D: Driver> Zen<D> {
    pub fn new(driver: D) -> Self {
        Zen { driver, unit: None, meter: EnergyMeter::default() }
    }

    fn one(&mut self, what: Read) -> Result<u64, String> {
        self.driver.read(what)?.first().copied().ok_or_else(|| "empty reply".into())
    }

    pub fn temperature(&mut self) -> Result<f32, String> {
        let raw = self.one(Read::Temperature)? as u32;
        decode_zen_temp(raw).ok_or_else(|| format!("implausible raw value {raw:#010x}"))
    }

    /// Ok(None) means the meter is still priming.
    pub fn power(&mut self, now: f64) -> Result<Option<f32>, String> {
        let unit = match self.unit {
            Some(u) => u,
            None => {
                let u = energy_unit(self.one(Read::PowerUnit)?);
                self.unit = Some(u);
                u
            }
        };
        let counter = self.one(Read::PackageEnergy)? as u32;
        Ok(self.meter.update(counter, unit, now))
    }

    /// The limits currently in force, including anything set in the BIOS.
    pub fn limits(&mut self) -> Result<TableLimits, String> {
        let result = self.read_limits();
        let _ = self.driver.read(Read::Close);
        result
    }

    fn read_limits(&mut self) -> Result<TableLimits, String> {
        let sensor = self.temperature().ok();
        let version = self.one(Read::TableVersion)? as u32;
        let layout = table_layout(version).ok_or_else(|| format!("unknown power table {version:#010x}"))?;
        // The CPU can turn down the first request; a second one shortly after is normally accepted.
        if self.driver.read(Read::TableRefresh).is_err() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.driver.read(Read::TableRefresh)?;
        }
        let table: Vec<f32> = self
            .driver
            .read(Read::Table)?
            .iter()
            .flat_map(|q| [f32::from_bits(*q as u32), f32::from_bits((*q >> 32) as u32)])
            .collect();
        limits_from_table(&table, layout, sensor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers with the values a real 7800X3D gave in the stage 1 test.
    struct Fake {
        table_temp: f32,
        refusals: u32,
        energy: u32,
    }
    impl Driver for Fake {
        fn read(&mut self, what: Read) -> Result<Vec<u64>, String> {
            Ok(match what {
                Read::Temperature => vec![((57 + 49) * 8) << 21 | 0x8_0000],
                Read::PowerUnit => vec![0x1000],
                Read::PackageEnergy => {
                    self.energy = self.energy.wrapping_add(65536 * 45);
                    vec![self.energy as u64]
                }
                Read::TableVersion => vec![0x54_0004, 0x1234],
                Read::TableRefresh if self.refusals > 0 => {
                    self.refusals -= 1;
                    return Err("busy".into());
                }
                Read::TableRefresh | Read::Close => vec![],
                Read::Table => {
                    let mut t = [0f32; 28];
                    (t[2], t[3], t[8], t[10], t[11]) = (162.0, 39.12, 120.0, 85.0, self.table_temp);
                    t.chunks(2).map(|p| p[0].to_bits() as u64 | (p[1].to_bits() as u64) << 32).collect()
                }
            })
        }
    }

    #[test]
    fn real_7800x3d_values() {
        let mut z = Zen::new(Fake { table_temp: 56.68, refusals: 1, energy: 0 });
        assert_eq!(z.temperature(), Ok(57.0));
        assert_eq!(z.power(0.0), Ok(None));
        assert_eq!(z.power(1.0), Ok(Some(45.0)));
        assert_eq!(z.limits(), Ok(TableLimits { watts: Some(162.0), temp: Some(85.0) }));
    }

    #[test]
    fn a_table_that_disagrees_is_ignored() {
        assert!(Zen::new(Fake { table_temp: 5.0, refusals: 0, energy: 0 }).limits().is_err());
        assert!(Zen::new(Fake { table_temp: 57.0, refusals: 9, energy: 0 }).limits().is_err());
    }
}
