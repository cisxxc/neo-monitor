//! What each part of the deck shows, and what the buttons do.
//! Every picture is described by a small "view"; it is redrawn only if its view changed.

use crate::deck::*;
use crate::draw::{Align, Canvas, Rgb, Size};

const BLACK: Rgb = [0, 0, 0];
const WHITE: Rgb = [0xFF, 0xFF, 0xFF];
const GREY: Rgb = [0xC8, 0xC8, 0xC8];
const TRACK: Rgb = [0x2C, 0x2C, 0x2C];
const BLUE: Rgb = [0x85, 0xB7, 0xEB];
const GREEN: Rgb = [0x5D, 0xCA, 0xA5];
const PURPLE: Rgb = [0xAF, 0xA9, 0xEC];
const AMBER: Rgb = [0xEF, 0x9F, 0x27];
const RED: Rgb = [0xF0, 0x70, 0x70];
const ALERT: Rgb = [0x50, 0x13, 0x13];
const TOUCH: Rgb = [0x18, 0x5F, 0xA5];
const TOUCH_HOT: Rgb = [0xC0, 0x20, 0x20];

// Tiles, in key order: top row CPU and RAM, bottom row GPU.
pub const CPU_USE: usize = 0;
pub const CPU_TEMP: usize = 1;
pub const CPU_WATTS: usize = 2;
pub const RAM: usize = 3;
pub const GPU_USE: usize = 4;
pub const GPU_TEMP: usize = 5;
pub const VRAM_TEMP: usize = 6;
pub const GPU_WATTS: usize = 7;

const NAMES: [&str; KEYS] = ["CPU usage", "CPU temp", "CPU power", "RAM", "GPU usage", "GPU temp", "VRAM temp", "GPU power"];
const PEAKS: [&str; KEYS] = ["CPU peak", "CPU peak", "CPU peak", "RAM peak", "GPU peak", "GPU peak", "VRAM peak", "GPU peak"];
const TEMPS: [usize; 3] = [CPU_TEMP, GPU_TEMP, VRAM_TEMP];

const PEAK_SECONDS: f64 = 3.0;
const HOLD_SECONDS: f64 = 1.0;
/// A temperature must stay red this long before the alert takes over the info bar,
/// and stay out of the red this long before it goes away.
const ALERT_SECONDS: f64 = 5.0;
#[derive(Clone, Copy, Default)]
pub struct Reading {
    pub now: [Option<f32>; KEYS],
    /// The hardware's own limit for each tile, where there is one.
    pub max: [Option<f32>; KEYS],
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Clock {
    pub year: u16,
    pub month: u16,
    pub weekday: u16, // 0 = Sunday
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Level {
    Normal,
    Warm,
    Hot,
}

#[derive(Clone, Copy, PartialEq)]
struct KeyView {
    tile: usize,
    label: &'static str,
    /// Whole units, except RAM which is tenths of a GB.
    value: Option<i32>,
    max: i32,
    level: Level,
}

#[derive(Clone, Copy, PartialEq)]
enum BarView {
    Clock(Clock),
    Power { cpu: Option<i32>, gpu: Option<i32> },
    Peaks([Option<i32>; 3]),
    Alert { tile: usize, value: i32, limit: i32 },
}
const PAGES: usize = 3;

#[derive(Default)]
struct Drawn {
    keys: [Option<KeyView>; KEYS],
    bar: Option<BarView>,
    touch: [Option<Rgb>; 2],
}

#[derive(Clone, Copy, Default)]
struct Alarm {
    hot_since: Option<f64>,
    cool_since: Option<f64>,
    on: bool,
    dismissed: bool,
}

pub struct Screen {
    /// Whether heat alerts may take over the info bar.
    pub alerts: bool,
    reading: Reading,
    clock: Clock,
    peak: [Option<f32>; KEYS],
    held: [bool; BUTTONS],
    hold_until: [Option<f64>; KEYS],
    note_until: [Option<(f64, &'static str)>; KEYS],
    alarms: [Alarm; 3],
    page: usize,
    drawn: Drawn,
}

impl Default for Screen {
    fn default() -> Self {
        Screen {
            alerts: true,
            reading: Reading::default(),
            clock: Clock::default(),
            peak: [None; KEYS],
            held: [false; BUTTONS],
            hold_until: [None; KEYS],
            note_until: [None; KEYS],
            alarms: [Alarm::default(); 3],
            page: 0,
            drawn: Drawn::default(),
        }
    }
}

impl Screen {
    /// Call once a second with fresh readings.
    pub fn update(&mut self, reading: Reading, clock: Clock, now: f64) {
        self.reading = reading;
        self.clock = clock;
        for (peak, v) in self.peak.iter_mut().zip(reading.now) {
            if let Some(v) = v {
                *peak = Some(peak.map_or(v, |p| p.max(v)));
            }
        }
        for (i, tile) in TEMPS.into_iter().enumerate() {
            let hot = self.level(tile, reading.now[tile]) == Level::Hot;
            let a = &mut self.alarms[i];
            if hot {
                a.cool_since = None;
                a.on |= now - *a.hot_since.get_or_insert(now) >= ALERT_SECONDS;
            } else {
                a.hot_since = None;
                if now - *a.cool_since.get_or_insert(now) >= ALERT_SECONDS {
                    (a.on, a.dismissed) = (false, false);
                }
            }
        }
    }

    /// The tile that should take over the info bar, if any.
    fn alert(&self) -> Option<usize> {
        self.alarms.iter().position(|a| self.alerts && a.on && !a.dismissed).map(|i| TEMPS[i])
    }

    /// Takes the current state of all buttons.
    pub fn buttons(&mut self, now: f64, state: [bool; BUTTONS]) {
        let before = std::mem::replace(&mut self.held, state);
        let pressed: [bool; BUTTONS] = std::array::from_fn(|i| state[i] && !before[i]);
        for key in 0..KEYS {
            if pressed[key] {
                self.note_until[key] = Some((now + PEAK_SECONDS, PEAKS[key]));
                self.hold_until[key] = Some(now + HOLD_SECONDS);
            }
            if !state[key] {
                self.hold_until[key] = None;
            }
        }
        if pressed[KEYS] || pressed[KEYS + 1] {
            if self.alert().is_some() {
                // The first touch puts the clock back; the alert returns only after a cool-down.
                self.alarms.iter_mut().filter(|a| a.on).for_each(|a| a.dismissed = true);
            } else {
                self.page = (self.page + if pressed[KEYS] { PAGES - 1 } else { 1 }) % PAGES;
            }
        }
    }

    /// Handles timed events that are due, and returns when the next one is.
    pub fn timers(&mut self, now: f64) -> Option<f64> {
        for key in 0..KEYS {
            if self.hold_until[key].is_some_and(|t| now >= t) {
                self.hold_until[key] = None;
                self.peak[key] = self.reading.now[key];
                self.note_until[key] = Some((now + PEAK_SECONDS, "Peak reset"));
            }
            if self.note_until[key].is_some_and(|(t, _)| now >= t) {
                self.note_until[key] = None;
            }
        }
        let notes = self.note_until.iter().flatten().map(|n| n.0);
        self.hold_until.iter().flatten().copied().chain(notes).reduce(f64::min)
    }

    /// Forgets what is on the deck, so that everything is sent again.
    pub fn redraw_all(&mut self) {
        self.drawn = Drawn::default();
        self.held = [false; BUTTONS];
        self.hold_until = [None; KEYS];
    }

    /// Where a tile turns amber and red.
    fn thresholds(&self, tile: usize) -> (f32, f32) {
        let max = self.reading.max[tile];
        match tile {
            CPU_TEMP => max.map_or((85.0, 92.0), |m| (m - 10.0, m - 3.0)),
            GPU_TEMP => max.map_or((80.0, 87.0), |m| (m - 10.0, m - 3.0)),
            // No card reports its own limit for this, so `max` is the level from the settings.
            VRAM_TEMP => max.map_or((90.0, 100.0), |m| (m - 10.0, m)),
            RAM => max.map_or((f32::MAX, f32::MAX), |m| (m * 0.80, m * 0.92)),
            _ => (f32::MAX, f32::MAX),
        }
    }

    fn level(&self, tile: usize, v: Option<f32>) -> Level {
        let (warm, hot) = self.thresholds(tile);
        match v {
            Some(v) if v >= hot => Level::Hot,
            Some(v) if v >= warm => Level::Warm,
            _ => Level::Normal,
        }
    }

    /// The value at which a dial, bar or fill is full.
    fn full_scale(&self, tile: usize) -> f32 {
        let max = self.reading.max[tile];
        match tile {
            VRAM_TEMP => self.thresholds(tile).1 + 5.0,
            CPU_TEMP | GPU_TEMP => max.unwrap_or(self.thresholds(tile).1 + 3.0),
            // Without a known limit, the bar grows to fit the highest value seen.
            CPU_WATTS | GPU_WATTS => max.or(self.peak[tile]).unwrap_or(100.0).max(50.0),
            RAM => max.unwrap_or(1.0),
            _ => 100.0,
        }
    }

    fn key_view(&self, tile: usize) -> KeyView {
        let (label, v) = match self.note_until[tile] {
            Some((_, label)) => (label, self.peak[tile]),
            None => (NAMES[tile], self.reading.now[tile]),
        };
        let unit = if tile == RAM { 10.0 } else { 1.0 };
        KeyView {
            tile,
            label,
            value: v.map(|v| (v * unit).round() as i32),
            max: (self.full_scale(tile) * unit).round() as i32,
            level: self.level(tile, v),
        }
    }

    fn bar_view(&self) -> BarView {
        let whole = |v: Option<f32>| v.map(|v| v.round() as i32);
        let now = &self.reading.now;
        if let Some(tile) = self.alert() {
            let limit = self.thresholds(tile).1.round() as i32;
            return BarView::Alert { tile, value: whole(now[tile]).unwrap_or(limit), limit };
        }
        match self.page {
            0 => BarView::Clock(self.clock),
            1 => BarView::Power { cpu: whole(now[CPU_WATTS]), gpu: whole(now[GPU_WATTS]) },
            _ => BarView::Peaks(TEMPS.map(|t| whole(self.peak[t]))),
        }
    }

    /// Sends whatever changed. After an error, call `redraw_all` once reconnected.
    pub fn render(&mut self, paint: &mut Painter, port: &mut impl Port) -> Result<(), String> {
        for key in 0..KEYS {
            let view = self.key_view(key);
            if self.drawn.keys[key] != Some(view) {
                draw_key(&mut paint.canvas, &view);
                paint.send_key(port, key)?;
                self.drawn.keys[key] = Some(view);
            }
        }
        let bar = self.bar_view();
        if self.drawn.bar != Some(bar) {
            draw_bar(&mut paint.canvas, bar);
            paint.send_bar(port)?;
            self.drawn.bar = Some(bar);
        }
        let hot = self.alerts && self.alarms.iter().any(|a| a.on);
        for side in 0..2 {
            let c = match (self.held[KEYS + side], hot) {
                (true, _) => WHITE,
                (_, true) => TOUCH_HOT,
                _ => TOUCH,
            };
            if self.drawn.touch[side] != Some(c) {
                touch_colour(port, side, c)?;
                self.drawn.touch[side] = Some(c);
            }
        }
        Ok(())
    }
}

fn draw_key(c: &mut Canvas, v: &KeyView) {
    c.reset(KEY_SIZE, KEY_SIZE, BLACK);
    let base = match v.tile {
        RAM => PURPLE,
        t if t < RAM => BLUE,
        _ => GREEN,
    };
    let colour = match v.level {
        Level::Normal => base,
        Level::Warm => AMBER,
        Level::Hot => RED,
    };
    let part = |from: i32| v.value.map_or(0.0, |n| (n - from) as f32 / (v.max - from).max(1) as f32).clamp(0.0, 1.0);
    match v.tile {
        CPU_USE | GPU_USE | CPU_TEMP | GPU_TEMP | VRAM_TEMP => {
            // Usage starts at 0%, temperatures at 20 C.
            let (from, unit) = if matches!(v.tile, CPU_USE | GPU_USE) { (0, "%") } else { (20, "\u{B0}C") };
            c.text(48, 16, Size::Small, Align::Centre, GREY, v.label);
            c.dial(48.0, 57.0, 31.0, 6.0, 1.0, TRACK);
            if let Some(n) = v.value {
                c.dial(48.0, 57.0, 31.0, 6.0, part(from), colour);
                c.text(48, 65, Size::Dial, Align::Centre, WHITE, &n.to_string());
                c.text(48, 89, Size::Small, Align::Centre, colour, unit);
            } else {
                c.text(48, 65, Size::Dial, Align::Centre, GREY, "-");
            }
            return;
        }
        RAM => {
            let h = (part(0) * KEY_SIZE as f32).round() as i32;
            let (top, w) = (KEY_SIZE as i32 - h, KEY_SIZE as i32);
            c.rect(0, top, w, h, colour.map(|x| (x as f32 * 0.32) as u8));
            // Soft enough that the numbers stay readable where the line passes behind them.
            c.rect(0, top, w, 2.min(h), colour.map(|x| (x as f32 * 0.6) as u8));
        }
        _ => {
            let lit = (part(0) * 10.0).round() as i32;
            for i in 0..10 {
                let on = match i {
                    9 => RED,
                    7 | 8 => AMBER,
                    _ => base,
                };
                c.rect(9 + i * 8, 69, 6, 18, if i < lit { on } else { TRACK });
            }
        }
    }
    c.text(48, 16, Size::Small, Align::Centre, GREY, v.label);
    let (number, unit) = match (v.value, v.tile) {
        (None, _) => ("-".into(), ""),
        (Some(n), RAM) => (format!("{}.{}", n / 10, n % 10), ""),
        (Some(n), _) => (n.to_string(), "W"),
    };
    // Centre the number and its unit together, as one piece.
    let gap = if unit.is_empty() { 0.0 } else { 3.0 };
    let wide = crate::draw::text_width(Size::Large, &number);
    let left = 48.0 - (wide + gap + crate::draw::text_width(Size::Medium, unit)) / 2.0;
    c.text(left.round() as i32, 48, Size::Large, Align::Left, WHITE, &number);
    c.text((left + wide + gap).round() as i32, 48, Size::Medium, Align::Left, GREY, unit);
    if v.tile == RAM && v.value.is_some() {
        c.text(48, 68, Size::Small, Align::Centre, WHITE, &format!("of {} GB", (v.max + 5) / 10));
    }
}

fn draw_bar(c: &mut Canvas, view: BarView) {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const RIGHT: i32 = BAR.0 as i32 - 9;
    c.reset(BAR.0, BAR.1, BLACK);
    match view {
        BarView::Clock(t) => {
            c.text(9, 39, Size::Clock, Align::Left, WHITE, &format!("{:02}:{:02}", t.hour, t.minute));
            let day = DAYS.get(t.weekday as usize).unwrap_or(&"");
            let month = MONTHS.get((t.month as usize).wrapping_sub(1)).unwrap_or(&"");
            c.text(RIGHT, 24, Size::Day, Align::Right, WHITE, day);
            c.text(RIGHT, 46, Size::Date, Align::Right, WHITE, &format!("{} {month} {}", t.day, t.year));
            c.rect(0, 55, BAR.0 as i32 * t.second.min(59) as i32 / 59, 3, BLUE);
        }
        BarView::Power { cpu, gpu } => {
            let total = cpu.unwrap_or(0) + gpu.unwrap_or(0);
            let main = if cpu.or(gpu).is_some() { format!("{total} W") } else { "-".into() };
            c.text(9, 38, Size::Large, Align::Left, WHITE, &main);
            for (y, name, w, colour) in [(23, "CPU", cpu, BLUE), (46, "GPU", gpu, GREEN)] {
                c.text(133, y, Size::Date, Align::Left, colour, name);
                c.text(RIGHT, y, Size::Date, Align::Right, WHITE, &w.map_or("-".into(), |w| format!("{w} W")));
            }
            if total > 0 {
                let split = BAR.0 as i32 * cpu.unwrap_or(0) / total;
                c.rect(0, 55, split, 3, BLUE);
                c.rect(split, 55, BAR.0 as i32 - split, 3, GREEN);
            }
        }
        BarView::Peaks(peaks) => {
            for ((x, name, colour), v) in [(44, "CPU max", BLUE), (124, "GPU max", GREEN), (204, "VRAM", GREEN)].into_iter().zip(peaks) {
                c.text(x, 17, Size::Small, Align::Centre, colour, name);
                c.text(x, 46, Size::Large, Align::Centre, WHITE, &v.map_or("-".into(), |v| format!("{v}\u{B0}")));
            }
        }
        BarView::Alert { tile, value, limit } => {
            c.rect(0, 0, BAR.0 as i32, BAR.1 as i32, ALERT);
            c.text(9, 24, Size::Date, Align::Left, WHITE, &format!("{} high", NAMES[tile]));
            c.text(9, 46, Size::Medium, Align::Left, WHITE, &format!("Red from {limit} \u{B0}C"));
            c.text(RIGHT, 40, Size::Clock, Align::Right, WHITE, &format!("{value}\u{B0}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::tests::Recorder;
    use crate::draw::text_width;

    fn reading(cpu_temp: f32) -> Reading {
        Reading {
            now: [Some(46.0), Some(cpu_temp), Some(62.0), Some(18.4), Some(93.0), Some(66.0), Some(78.0), Some(401.0)],
            max: [None, Some(85.0), Some(162.0), Some(31.7), None, Some(90.0), None, Some(575.0)],
        }
    }
    fn at(second: u16) -> Clock {
        Clock { year: 2026, month: 12, weekday: 0, day: 27, hour: 21, minute: 47, second }
    }
    fn press(i: usize) -> [bool; BUTTONS] {
        std::array::from_fn(|k| k == i)
    }
    const NONE: [bool; BUTTONS] = [false; BUTTONS];

    #[test]
    fn only_changes_are_sent() {
        let (mut s, mut p, mut r) = (Screen::default(), Painter::new(), Recorder::default());
        s.update(reading(59.4), at(0), 0.0);
        s.render(&mut p, &mut r).unwrap();
        assert_eq!(r.pictures, 9); // 8 keys and the bar
        s.update(reading(59.2), at(0), 60.0); // still shows 59
        s.render(&mut p, &mut r).unwrap();
        assert_eq!(r.pictures, 9);
        s.update(reading(61.0), at(1), 61.0); // one tile and the bar
        s.render(&mut p, &mut r).unwrap();
        assert_eq!(r.pictures, 11);
        assert_eq!(r.features.len(), 2); // touch points only once
    }

    #[test]
    fn everything_returns_after_unplugging() {
        let (mut s, mut p, mut r) = (Screen::default(), Painter::new(), Recorder::default());
        s.update(reading(50.0), at(0), 0.0);
        s.render(&mut p, &mut r).unwrap();
        r.unplugged = true;
        s.update(reading(55.0), at(1), 1.0);
        assert!(s.render(&mut p, &mut r).is_err());
        let mut r = Recorder::default();
        s.redraw_all();
        s.render(&mut p, &mut r).unwrap();
        assert_eq!((r.pictures, r.features.len()), (9, 2));
    }

    #[test]
    fn peaks_show_then_clear_and_hold_resets_one_tile() {
        let mut s = Screen::default();
        s.update(reading(80.0), at(0), 0.0);
        s.update(reading(60.0), at(1), 1.0);
        s.buttons(10.0, press(1));
        assert_eq!((s.key_view(1).label, s.key_view(1).value), ("CPU peak", Some(80)));
        s.buttons(10.2, NONE);
        assert_eq!(s.timers(10.3), Some(13.0));
        assert_eq!(s.timers(13.0), None);
        assert_eq!((s.key_view(1).label, s.key_view(1).value), ("CPU temp", Some(60)));
        s.peak[7] = Some(500.0);
        s.buttons(20.0, press(1));
        assert_eq!(s.timers(20.0), Some(21.0));
        s.timers(21.0);
        assert_eq!((s.key_view(1).label, s.key_view(1).value), ("Peak reset", Some(60)));
        assert_eq!(s.peak[7], Some(500.0));
    }

    #[test]
    fn touch_points_go_round_the_pages() {
        let mut s = Screen::default();
        for (side, pages) in [(9, [1, 2, 0]), (8, [2, 1, 0])] {
            for page in pages {
                s.buttons(0.0, press(side));
                s.buttons(0.1, NONE);
                assert_eq!(s.page, page);
            }
        }
    }

    #[test]
    fn alert_waits_can_be_dismissed_and_rearms() {
        let mut s = Screen::default();
        let mut now = 0.0;
        let mut run = |s: &mut Screen, t: f32, seconds: u32| {
            for _ in 0..seconds {
                s.update(reading(t), at(0), now);
                now += 1.0;
            }
        };
        run(&mut s, 83.0, 5);
        assert_eq!(s.alert(), None); // a short spike is ignored
        run(&mut s, 83.0, 1);
        assert_eq!(s.alert(), Some(CPU_TEMP));
        run(&mut s, 70.0, 3);
        assert_eq!(s.alert(), Some(CPU_TEMP)); // no flicker around the limit
        run(&mut s, 83.0, 2);
        s.buttons(0.0, press(9));
        assert_eq!((s.alert(), s.page), (None, 0)); // dismissed, without changing page
        run(&mut s, 83.0, 30);
        assert_eq!(s.alert(), None);
        run(&mut s, 60.0, 6);
        run(&mut s, 83.0, 6);
        assert_eq!(s.alert(), Some(CPU_TEMP)); // cooled down, so it can warn again
        s.alerts = false;
        assert_eq!(s.alert(), None);
    }

    #[test]
    fn colours_follow_the_hardware_limits() {
        let mut s = Screen::default();
        s.update(reading(50.0), at(0), 0.0);
        for (tile, warm, hot) in [(CPU_TEMP, 75.0, 82.0), (GPU_TEMP, 80.0, 87.0), (VRAM_TEMP, 90.0, 100.0)] {
            assert_eq!(s.level(tile, Some(warm - 0.1)), Level::Normal);
            assert_eq!(s.level(tile, Some(warm)), Level::Warm);
            assert_eq!(s.level(tile, Some(hot)), Level::Hot);
        }
        assert_eq!(s.level(RAM, Some(30.0)), Level::Hot);
        assert_eq!(s.level(GPU_WATTS, Some(600.0)), Level::Normal);
    }

    #[test]
    fn unknown_power_limit_uses_the_peak() {
        let mut s = Screen::default();
        let mut r = reading(50.0);
        r.max[CPU_WATTS] = None;
        r.now[CPU_WATTS] = Some(140.0);
        s.update(r, at(0), 0.0);
        assert_eq!(s.full_scale(CPU_WATTS), 140.0);
    }

    #[test]
    fn text_fits() {
        let left = 248.0 - 9.0 - 9.0 - text_width(Size::Clock, "00:00") - 6.0;
        for day in ["Wednesday", "Saturday"] {
            assert!(text_width(Size::Day, day) <= left, "{day}");
        }
        for m in ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"] {
            assert!(text_width(Size::Date, &format!("30 {m} 2026")) <= left, "{m}");
        }
        for t in NAMES.iter().chain(&PEAKS).chain(&["Peak reset", "of 192 GB"]) {
            assert!(text_width(Size::Small, t) <= 80.0, "{t}");
        }
        assert!(8.0 + text_width(Size::Large, "575") + 4.0 + text_width(Size::Medium, "W") <= 92.0);
        assert!(text_width(Size::Large, "1175 W") <= 118.0);
    }

    /// Times a busy second (every tile and the bar change): cargo test --release cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn cost() {
        struct Sink(usize);
        impl Port for Sink {
            fn write(&mut self, _: &[u8; 1024]) -> Result<(), String> {
                self.0 += 1;
                Ok(())
            }
            fn feature(&mut self, _: &[u8; 32]) -> Result<(), String> {
                Ok(())
            }
        }
        let (mut s, mut p, mut port) = (Screen::default(), Painter::new(), Sink(0));
        let start = std::time::Instant::now();
        for i in 0..2000u32 {
            let mut r = reading(50.0 + (i % 20) as f32);
            r.now.iter_mut().flatten().for_each(|v| *v += (i % 7) as f32);
            s.update(r, at((i % 60) as u16), i as f64);
            s.render(&mut p, &mut port).unwrap();
        }
        println!("{:.3} ms and {} USB packets per busy second", start.elapsed().as_secs_f64() / 2.0, port.0 / 2000);
    }

    /// Saves the exact pictures the deck would receive: PREVIEW=folder cargo test previews -- --ignored
    #[test]
    #[ignore]
    fn previews() {
        let dir = std::env::var("PREVIEW").unwrap();
        let mut p = Painter::new();
        for (name, load, page, key) in
            [("idle", 0.05, 0, None), ("game", 0.8, 1, None), ("hot", 1.0, 0, None), ("peak", 0.5, 2, Some(7)), ("wed", 0.3, 0, None), ("missing", 0.0, 1, None)]
        {
            let mut s = Screen { page, ..Default::default() };
            let mut clock = at(37);
            if name == "wed" {
                (clock.weekday, clock.day, clock.month) = (3, 30, 9);
            }
            for i in 0..60 {
                let wave = ((i as f32 * 0.9).sin() + (i as f32 * 0.37).cos()) * 7.0;
                let l: f32 = load;
                let mut r = reading(40.0 + 45.0 * l);
                r.now[CPU_USE] = Some((60.0 * l + wave * (0.2 + l)).clamp(0.0, 100.0));
                r.now[CPU_WATTS] = Some(25.0 + 130.0 * l);
                r.now[RAM] = Some(7.7 + 22.0 * l);
                r.now[GPU_USE] = Some((96.0 * l + wave * 0.5 * (0.2 + l)).clamp(0.0, 100.0));
                r.now[GPU_TEMP] = Some(38.0 + 45.0 * l);
                r.now[VRAM_TEMP] = Some(44.0 + 50.0 * l);
                r.now[GPU_WATTS] = Some(45.0 + 520.0 * l);
                if name == "missing" {
                    r = Reading::default();
                }
                s.update(r, clock, i as f64);
            }
            if let Some(k) = key {
                s.buttons(60.0, press(k));
            }
            let mut r = Recorder::default();
            s.render(&mut p, &mut r).unwrap();
            for (i, k) in r.keys.iter().enumerate() {
                std::fs::write(format!("{dir}/{name}-key{i}.jpg"), k).unwrap();
            }
            std::fs::write(format!("{dir}/{name}-bar.jpg"), &r.bar).unwrap();
        }
    }
}
