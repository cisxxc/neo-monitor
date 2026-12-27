//! Pure maths and decision rules. Nothing here touches hardware, so it is all unit tested.

/// Converts the raw Zen temperature register (SMN 0x59800) to degrees C.
pub fn decode_zen_temp(raw: u32) -> Option<f32> {
    if raw == 0 || raw == u32::MAX {
        return None;
    }
    let shifted = raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000;
    let t = (raw >> 21) as f32 * 0.125 - if shifted { 49.0 } else { 0.0 };
    (-40.0..=150.0).contains(&t).then_some(t)
}

/// Joules per counter step, from the power unit register.
pub fn energy_unit(raw: u64) -> f64 {
    0.5f64.powi(((raw >> 8) & 0x1F) as i32)
}

/// Turns a rolling 32-bit energy counter into watts.
#[derive(Default)]
pub struct EnergyMeter {
    last: Option<(u32, f64)>,
}

impl EnergyMeter {
    /// `now` is seconds on any steady clock. The first call only primes the meter.
    pub fn update(&mut self, counter: u32, unit: f64, now: f64) -> Option<f32> {
        let previous = self.last.replace((counter, now));
        let (old, then) = previous?;
        let dt = now - then;
        // After a long gap (sleep) the counter may have rolled over more than once.
        if dt <= 0.05 || dt > 60.0 {
            return None;
        }
        // wrapping_sub gives the right answer across a rollover.
        let watts = counter.wrapping_sub(old) as f64 * unit / dt;
        (watts < 2000.0).then_some(watts as f32)
    }
}

/// Where the interesting values sit in a CPU's power table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableLayout {
    pub watt_limit: usize,
    pub temp_limit: usize,
    pub temp_now: usize,
}

pub fn table_layout(version: u32) -> Option<TableLayout> {
    let l = |watt_limit, temp_limit, temp_now| {
        Some(TableLayout { watt_limit, temp_limit, temp_now })
    };
    match version {
        0x24_0903 => l(0, 4, 5), // Zen 2
        0x62_0205 => l(2, 10, 11), // Zen 5
        0x62_1202 => l(0, 10, 11), // Zen 5
        _ => match version >> 16 {
            0x24 | 0x38 => l(0, 4, 5), // Zen 2, Zen 3
            0x54 | 0x62 => l(2, 10, 11), // Zen 4 (confirmed on a 7800X3D), other Zen 5
            _ => None,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableLimits {
    pub watts: Option<f32>,
    pub temp: Option<f32>,
}

/// Reads limits from the table, but only if the table's own temperature agrees with the
/// separate temperature sensor. That guards against a wrong or changed layout.
pub fn limits_from_table(t: &[f32], l: TableLayout, sensor_temp: Option<f32>) -> Result<TableLimits, String> {
    let get = |i: usize| t.get(i).copied().filter(|v| v.is_finite());
    let sensor = sensor_temp.ok_or("no CPU temperature to check the table against")?;
    let table_temp = get(l.temp_now).ok_or("temperature slot is empty")?;
    if (table_temp - sensor).abs() > 15.0 {
        return Err(format!(
            "table temperature {table_temp:.1} C does not match the sensor {sensor:.1} C"
        ));
    }
    Ok(TableLimits {
        // Boards with unlocked power report huge numbers; treat those as "no limit".
        watts: get(l.watt_limit).filter(|v| (10.0..=500.0).contains(v)),
        temp: get(l.temp_limit).filter(|v| (50.0..=125.0).contains(v)),
    })
}

/// Which NVAPI thermal slot holds memory temperature, by NVML architecture number.
pub fn vram_slot(architecture: u32, name: &str) -> usize {
    if architecture == 10 || name.contains("RTX 50") {
        2 // Blackwell
    } else if architecture == 9 || name.contains("RTX 40") {
        7 // Ada
    } else {
        9
    }
}

/// NVAPI reports temperatures in 1/256 degree steps.
pub fn decode_vram_temp(raw: i32) -> Option<f32> {
    let t = raw as f32 / 256.0;
    (t > 0.0 && t < 150.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_decoding() {
        // 67.5 C stored with the 49 degree shift: (67.5 + 49) / 0.125 = 932
        assert_eq!(decode_zen_temp(932 << 21 | 0x8_0000), Some(67.5));
        assert_eq!(decode_zen_temp(932 << 21 | 0x3_0000), Some(67.5));
        assert_eq!(decode_zen_temp(540 << 21), Some(67.5));
        assert_eq!(decode_zen_temp(0), None);
        assert_eq!(decode_zen_temp(u32::MAX), None);
    }

    #[test]
    fn power_from_energy() {
        let unit = energy_unit(0x000A_1003); // 2^-16 J
        assert_eq!(unit, 1.0 / 65536.0);
        let mut m = EnergyMeter::default();
        assert_eq!(m.update(1000, unit, 0.0), None);
        assert_eq!(m.update(1000 + 65536 * 80, unit, 1.0), Some(80.0));
    }

    #[test]
    fn power_survives_counter_rollover() {
        let unit = 1.0 / 65536.0;
        let mut m = EnergyMeter::default();
        let start = u32::MAX - 65536 * 10;
        m.update(start, unit, 0.0);
        let w = m.update(start.wrapping_add(65536 * 80), unit, 1.0).unwrap();
        assert!((w - 80.0).abs() < 0.01);
    }

    #[test]
    fn power_skips_the_sample_after_sleep() {
        let mut m = EnergyMeter::default();
        m.update(0, 1.0 / 65536.0, 0.0);
        assert_eq!(m.update(500, 1.0 / 65536.0, 3600.0), None);
        assert!(m.update(65536, 1.0 / 65536.0, 3601.0).is_some());
    }

    fn zen4_table() -> Vec<f32> {
        let mut t = vec![0.0; 28];
        (t[2], t[3], t[10], t[11]) = (162.0, 45.0, 89.0, 52.0);
        t
    }

    #[test]
    fn zen4_limits() {
        let l = table_layout(0x54_0004).unwrap();
        let got = limits_from_table(&zen4_table(), l, Some(53.0)).unwrap();
        assert_eq!(got, TableLimits { watts: Some(162.0), temp: Some(89.0) });
    }

    #[test]
    fn mismatched_table_is_rejected() {
        let l = table_layout(0x54_0004).unwrap();
        assert!(limits_from_table(&zen4_table(), l, Some(80.0)).is_err());
        assert!(limits_from_table(&zen4_table(), l, None).is_err());
        assert!(limits_from_table(&[], l, Some(50.0)).is_err());
    }

    #[test]
    fn vram() {
        assert_eq!(vram_slot(10, "NVIDIA GeForce RTX 5090"), 2);
        assert_eq!(vram_slot(9, "NVIDIA GeForce RTX 4090"), 7);
        assert_eq!(vram_slot(7, "NVIDIA GeForce RTX 3090"), 9);
        assert_eq!(decode_vram_temp(78 * 256 + 128), Some(78.5));
        assert_eq!(decode_vram_temp(0), None);
        assert_eq!(decode_vram_temp(255 * 256), None);
    }
}
