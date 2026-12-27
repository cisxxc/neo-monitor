//! The optional settings file: simple `name = value` lines.

pub const DEFAULT_FILE: &str = "\
; Neo Monitor settings
; Save this file, then click the tray icon and choose Reload settings.

; Screen brightness, 0 to 100
brightness = 60

; Seconds between updates, 1 to 10
refresh_seconds = 1

; Red alert on the info bar when something stays too hot (on / off)
alerts = on

; Turn the deck off while Windows is locked or the monitor is asleep (on / off)
off_when_away = on

; Limits: auto follows your hardware and BIOS, or type a number
cpu_max_watts = auto
cpu_max_temp = auto
gpu_max_watts = auto
gpu_max_temp = auto

; VRAM temperature that counts as too hot (amber starts 10 below)
vram_hot = 100
";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub brightness: u8,
    pub refresh_seconds: u32,
    pub alerts: bool,
    pub off_when_away: bool,
    pub cpu_max_watts: Option<f32>,
    pub cpu_max_temp: Option<f32>,
    pub gpu_max_watts: Option<f32>,
    pub gpu_max_temp: Option<f32>,
    pub vram_hot: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            brightness: 60,
            refresh_seconds: 1,
            alerts: true,
            off_when_away: true,
            cpu_max_watts: None,
            cpu_max_temp: None,
            gpu_max_watts: None,
            gpu_max_temp: None,
            vram_hot: 100.0,
        }
    }
}

impl Settings {
    /// Reads the text of a settings file. A bad line keeps its default and is reported.
    pub fn parse(text: &str) -> (Settings, Option<String>) {
        let mut s = Settings::default();
        let mut problem = None;
        for line in text.trim_start_matches('\u{FEFF}').lines() {
            let line = line.split(';').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let ok = line.split_once('=').is_some_and(|(k, v)| s.set(k.trim(), v.trim()).is_some());
            if !ok && problem.is_none() {
                problem = Some(format!("Settings: can't use \"{line}\""));
            }
        }
        (s, problem)
    }

    fn set(&mut self, key: &str, v: &str) -> Option<()> {
        let switch = || match v.to_ascii_lowercase().as_str() {
            "on" | "yes" | "true" => Some(true),
            "off" | "no" | "false" => Some(false),
            _ => None,
        };
        let within = |lo: f32, hi: f32| v.parse::<f32>().ok().filter(|n| (lo..=hi).contains(n));
        let limit = |lo, hi| if v.eq_ignore_ascii_case("auto") { Some(None) } else { within(lo, hi).map(Some) };
        match key {
            "brightness" => self.brightness = within(0.0, 100.0)? as u8,
            "refresh_seconds" => self.refresh_seconds = within(1.0, 10.0)? as u32,
            "alerts" => self.alerts = switch()?,
            "off_when_away" => self.off_when_away = switch()?,
            "cpu_max_watts" => self.cpu_max_watts = limit(10.0, 2000.0)?,
            "cpu_max_temp" => self.cpu_max_temp = limit(40.0, 125.0)?,
            "gpu_max_watts" => self.gpu_max_watts = limit(10.0, 2000.0)?,
            "gpu_max_temp" => self.gpu_max_temp = limit(40.0, 125.0)?,
            "vram_hot" => self.vram_hot = within(40.0, 125.0)?,
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_supplied_file_matches_the_defaults() {
        assert_eq!(Settings::parse(DEFAULT_FILE), (Settings::default(), None));
        assert_eq!(Settings::parse(""), (Settings::default(), None));
    }

    #[test]
    fn values_are_read_and_mistakes_are_reported() {
        let (s, p) = Settings::parse("\u{FEFF}brightness=35 ; dim\r\ncpu_max_watts = 90\r\nalerts = OFF\r\nrefresh_seconds = 0\r\nnonsense");
        assert_eq!((s.brightness, s.cpu_max_watts, s.alerts, s.refresh_seconds), (35, Some(90.0), false, 1));
        assert_eq!(p.unwrap(), "Settings: can't use \"refresh_seconds = 0\"");
    }
}
