//! Stream Deck Neo hardware monitor.
//! One thread that sleeps until something is due. No log files, no network.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod deck;
mod draw;
mod jpeg;
mod logic;
mod screen;
mod settings;
mod zen;
#[cfg(windows)]
mod hid;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
mod pawnio;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod win;

#[cfg(not(windows))]
fn main() {
    eprintln!("This program only runs on Windows.");
}

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(windows)]
mod app {
    use crate::deck::{self, Painter};
    use crate::screen::*;
    use crate::settings::Settings;
    use crate::tray::{self, Item, Tray};
    use crate::{hid::Hid, install, nvidia::Gpu, pawnio::PawnIo, win, zen::Zen};
    use std::path::PathBuf;
    use std::time::Instant;

    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const DECK_RETRY: f64 = 2.0;
    const GPU_RETRY: f64 = 10.0;
    const GPU_TRIES: u32 = 6;

    const START_WITH_WINDOWS: usize = 1;
    const SETTINGS: usize = 2;
    const RELOAD: usize = 3;
    const QUIT: usize = 4;

    pub fn run() {
        let has = |flag: &str| std::env::args().any(|a| a == flag);
        // Used by the installer, which is already an administrator. The exit code says if it worked.
        if has("--autostart-on") {
            std::process::exit(install::turn_on().is_err() as i32);
        }
        // CPU temperature and power need administrator rights.
        if !has("--elevated") && !has("--no-admin") && !win::is_admin() && win::relaunch_as_admin("--elevated") {
            return;
        }
        if !win::only_copy() {
            return tray::message("Neo Monitor is already running. Look for its icon near the clock.");
        }
        win::be_quiet();
        match Tray::new() {
            Ok(tray) => Monitor::new(tray).run(),
            Err(e) => tray::message(&e),
        }
    }

    fn settings_path() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Neo Monitor").join("settings.ini"))
    }

    struct Monitor {
        tray: Tray,
        settings: Settings,
        screen: Screen,
        painter: Painter,
        cpu: Option<Zen<PawnIo>>,
        gpu: Option<Gpu>,
        usage: win::CpuUsage,
        /// Limits as reported by the hardware, before any overrides.
        limits: [Option<f32>; 8],
        port: Option<Hid>,
        deck_status: String,
        /// Things the user should know about, shown in the menu: CPU, settings.
        problems: [Option<String>; 2],
        start: Instant,
        cpu_time_at_start: f64,
        next_tick: f64,
        next_deck_try: f64,
        next_gpu_try: f64,
        gpu_tries: u32,
        locked: bool,
        display_off: bool,
        away: bool,
    }

    impl Monitor {
        fn new(tray: Tray) -> Self {
            Monitor {
                tray,
                settings: Settings::default(),
                screen: Screen::default(),
                painter: Painter::new(),
                cpu: None,
                gpu: None,
                usage: win::CpuUsage::default(),
                limits: [None; 8],
                port: None,
                deck_status: "Looking for the Stream Deck Neo".into(),
                problems: [None, None],
                start: Instant::now(),
                cpu_time_at_start: win::own_cost().1,
                next_tick: 0.0,
                next_deck_try: 0.0,
                next_gpu_try: 0.0,
                gpu_tries: 0,
                locked: false,
                display_off: false,
                away: false,
            }
        }

        fn now(&self) -> f64 {
            self.start.elapsed().as_secs_f64()
        }

        fn run(mut self) {
            self.load_settings();
            match PawnIo::new() {
                Ok(d) => self.cpu = Some(Zen::new(d)),
                Err(e) => {
                    self.tray.notify(&format!("No CPU temperature or power: {e}"));
                    self.problems[0] = Some(format!("CPU sensors: {e}"));
                }
            }
            self.read_cpu_limits();
            self.limits[RAM] = win::ram().map(|r| r.1);
            self.usage.update();

            loop {
                let mut wake = f64::MAX;
                if !self.away {
                    let now = self.now();
                    if now >= self.next_tick {
                        self.tick(now);
                    }
                    if self.port.is_none() && now >= self.next_deck_try {
                        self.connect(now);
                    }
                    let timer = self.buttons_and_draw(now);
                    wake = timer.map_or(self.next_tick, |t| t.min(self.next_tick));
                }
                let ms = if wake == f64::MAX { u32::MAX } else { ((wake - self.now()).max(0.0) * 1000.0).ceil() as u32 };
                let events = self.tray.wait(self.port.as_ref().map(Hid::event), ms);
                if events & tray::QUIT != 0 || (events != 0 && self.handle(events)) {
                    break;
                }
                if self.away {
                    self.ignore_buttons();
                }
            }
            if let Some(p) = &mut self.port {
                let _ = deck::brightness(p, self.settings.brightness).and_then(|_| deck::show_logo(p));
            }
        }

        /// Reads every sensor once.
        fn tick(&mut self, now: f64) {
            let (clock, ms) = win::clock();
            // Aim just past a whole second, so that the clock changes on time.
            self.next_tick = now + self.settings.refresh_seconds as f64 - (ms.min(999) as f64 - 5.0) / 1000.0;

            if self.gpu.is_none() && self.gpu_tries < GPU_TRIES && now >= self.next_gpu_try {
                // At sign-in the graphics driver may still be starting.
                self.gpu_tries += 1;
                self.next_gpu_try = now + GPU_RETRY;
                self.gpu = Gpu::new().ok();
                if let Some(g) = &self.gpu {
                    (self.limits[GPU_WATTS], self.limits[GPU_TEMP]) = (g.max_watts, g.max_temp);
                }
            }

            let mut v = [None; 8];
            v[CPU_USE] = self.usage.update();
            v[RAM] = win::ram().map(|r| r.0);
            if let Some(z) = &mut self.cpu {
                v[CPU_TEMP] = z.temperature().ok();
                v[CPU_WATTS] = z.power(now).ok().flatten();
            }
            if let Some(g) = &self.gpu {
                v[GPU_USE] = g.usage();
                v[GPU_TEMP] = g.temperature();
                v[VRAM_TEMP] = g.vram_temperature().ok();
                v[GPU_WATTS] = g.power();
                if v[GPU_TEMP].is_none() && v[GPU_WATTS].is_none() {
                    // The driver was updated or restarted: connect to it again shortly.
                    self.gpu = None;
                    self.gpu_tries = 0;
                    self.next_gpu_try = now + GPU_RETRY;
                }
            }

            let s = &self.settings;
            let mut max = self.limits;
            max[CPU_WATTS] = s.cpu_max_watts.or(max[CPU_WATTS]);
            max[CPU_TEMP] = s.cpu_max_temp.or(max[CPU_TEMP]);
            max[GPU_WATTS] = s.gpu_max_watts.or(max[GPU_WATTS]);
            max[GPU_TEMP] = s.gpu_max_temp.or(max[GPU_TEMP]);
            max[VRAM_TEMP] = Some(s.vram_hot);
            self.screen.update(Reading { now: v, max }, clock, now);
        }

        fn connect(&mut self, now: f64) {
            self.next_deck_try = now + DECK_RETRY;
            let status = match Hid::open() {
                // Both programs would draw over each other, so wait for Elgato's to be closed.
                Ok(Some(_)) if win::is_running("StreamDeck.exe") => Err("Quit Elgato's Stream Deck app to use the deck".into()),
                Ok(Some(mut p)) => deck::brightness(&mut p, self.settings.brightness).map(|_| {
                    self.screen.redraw_all();
                    self.port = Some(p);
                }),
                Ok(None) => Err("Stream Deck Neo not found".into()),
                Err(e) => Err(e),
            };
            let text = status.err().unwrap_or("Deck connected".into());
            if text != self.deck_status {
                if text.starts_with("Quit") {
                    self.tray.notify(&text);
                }
                self.tray.tooltip(&format!("Neo Monitor: {text}"));
                self.deck_status = text;
            }
        }

        /// Handles key presses and sends what changed. Returns when a timed event is due.
        fn buttons_and_draw(&mut self, now: f64) -> Option<f64> {
            let mut failed = false;
            if let Some(p) = &mut self.port {
                loop {
                    match p.buttons() {
                        Ok(Some(state)) => self.screen.buttons(now, state),
                        Ok(None) => break,
                        Err(_) => {
                            failed = true;
                            break;
                        }
                    }
                }
            }
            let timer = self.screen.timers(now);
            if let (Some(p), false) = (&mut self.port, failed) {
                failed = self.screen.render(&mut self.painter, p).is_err();
            }
            if failed {
                self.port = None;
                self.next_deck_try = now + DECK_RETRY;
            }
            timer
        }

        /// While the deck is off, key presses are read and thrown away.
        fn ignore_buttons(&mut self) {
            if let Some(p) = &mut self.port {
                loop {
                    match p.buttons() {
                        Ok(Some(_)) => {}
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }
                self.port = None;
            }
        }

        /// Returns true if it is time to quit.
        fn handle(&mut self, e: u32) -> bool {
            if e & (tray::DISPLAY_OFF | tray::DISPLAY_ON) != 0 {
                self.display_off = e & tray::DISPLAY_OFF != 0;
            }
            if e & (tray::LOCKED | tray::UNLOCKED) != 0 {
                self.locked = e & tray::LOCKED != 0;
            }
            if e & tray::RESUMED != 0 {
                // After sleep the deck may have lost power, and limits can change.
                self.port = None;
                self.next_deck_try = 0.0;
                self.read_cpu_limits();
            }
            let quit = e & tray::MENU != 0 && self.menu();
            self.update_away();
            quit
        }

        /// Stops everything while nobody can see the deck.
        fn update_away(&mut self) {
            let away = self.settings.off_when_away && (self.locked || self.display_off);
            if away == self.away {
                return;
            }
            self.away = away;
            let level = if away { 0 } else { self.settings.brightness };
            if let Some(p) = &mut self.port {
                if deck::brightness(p, level).is_err() {
                    self.port = None;
                }
            }
            if !away {
                self.next_tick = 0.0;
                self.next_deck_try = 0.0;
                self.usage.update();
            }
        }

        fn read_cpu_limits(&mut self) {
            if let Some(Ok(l)) = self.cpu.as_mut().map(Zen::limits) {
                self.limits[CPU_WATTS] = l.watts.or(self.limits[CPU_WATTS]);
                self.limits[CPU_TEMP] = l.temp.or(self.limits[CPU_TEMP]);
            }
        }

        fn load_settings(&mut self) {
            let text = settings_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            (self.settings, self.problems[1]) = Settings::parse(&text);
            if let Some(p) = &self.problems[1] {
                self.tray.notify(p);
            }
            self.screen.alerts = self.settings.alerts;
            if let (Some(p), false) = (&mut self.port, self.away) {
                let _ = deck::brightness(p, self.settings.brightness);
            }
            self.next_tick = 0.0;
        }

        /// Shows the menu and does what was chosen. Returns true for Quit.
        fn menu(&mut self) -> bool {
            let (mb, used) = win::own_cost();
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
            let cost = format!(
                "Using {mb:.1} MB and {:.3}% CPU",
                100.0 * (used - self.cpu_time_at_start) / self.now().max(1.0) / threads
            );
            let title = format!("Neo Monitor {VERSION}");
            let auto = install::starts_with_windows();
            let mut items = vec![Item::Info(&title), Item::Info(&self.deck_status), Item::Info(&cost)];
            items.extend(self.problems.iter().flatten().map(|p| Item::Info(p)));
            items.extend([
                Item::Line,
                Item::Tick(START_WITH_WINDOWS, "Start with Windows", auto),
                Item::Action(SETTINGS, "Edit settings"),
                Item::Action(RELOAD, "Reload settings"),
                Item::Line,
                Item::Action(QUIT, "Quit"),
            ]);
            let chosen = self.tray.menu(&items);
            let result = match chosen {
                START_WITH_WINDOWS if !win::is_admin() => Err("This needs administrator rights. Quit, then start Neo Monitor again and accept the prompt.".into()),
                START_WITH_WINDOWS if auto => install::turn_off(),
                START_WITH_WINDOWS => install::turn_on(),
                SETTINGS => settings_path().ok_or("The settings folder was not found".into()).and_then(|p| install::open_settings(&p)),
                RELOAD => {
                    self.load_settings();
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(e) = result {
                tray::message(&e);
            }
            chosen == QUIT
        }
    }
}
