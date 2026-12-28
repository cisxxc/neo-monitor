//! The tray icon, its menu, and the Windows messages about power, locking and shutdown.

use crate::win::{wide, Handle};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

type Proc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
struct WindowClass {
    style: u32,
    proc: Proc,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    brush: Handle,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
struct NotifyIcon {
    size: u32,
    window: Handle,
    id: u32,
    flags: u32,
    message: u32,
    icon: Handle,
    tip: [u16; 128],
    state: [u32; 2],
    info: [u16; 256],
    version: u32,
    title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon_icon: Handle,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct Message {
    window: Handle,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    at: Point,
    private: u32,
}

#[repr(C)]
#[derive(PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);
#[repr(C)]
struct PowerSetting {
    which: Guid,
    length: u32,
    value: u32,
}
const DISPLAY_STATE: Guid = Guid(0x6FE6_9556, 0x704A, 0x47A0, [0x8F, 0x24, 0xC2, 0x8D, 0x93, 0x6F, 0xDA, 0x47]);

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(c: *const WindowClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Handle, menu: Handle, inst: Handle, p: *const c_void) -> Handle;
    fn DefWindowProcW(w: Handle, m: u32, a: usize, b: isize) -> isize;
    fn PeekMessageW(m: *mut Message, w: Handle, lo: u32, hi: u32, remove: u32) -> i32;
    fn DispatchMessageW(m: *const Message) -> isize;
    fn MsgWaitForMultipleObjectsEx(n: u32, h: *const Handle, ms: u32, wake: u32, flags: u32) -> u32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn ChangeWindowMessageFilterEx(w: Handle, m: u32, action: u32, r: *mut c_void) -> i32;
    fn RegisterPowerSettingNotification(h: Handle, which: *const Guid, flags: u32) -> Handle;
    fn LoadImageW(inst: Handle, id: *const u16, kind: u32, w: i32, h: i32, flags: u32) -> Handle;
    fn GetSystemMetrics(which: i32) -> i32;
    fn CreatePopupMenu() -> Handle;
    fn AppendMenuW(m: Handle, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(m: Handle, flags: u32, x: i32, y: i32, r: i32, w: Handle, rect: *const c_void) -> i32;
    fn DestroyMenu(m: Handle) -> i32;
    fn GetCursorPos(p: *mut Point) -> i32;
    fn SetForegroundWindow(w: Handle) -> i32;
    fn PostMessageW(w: Handle, m: u32, a: usize, b: isize) -> i32;
    fn MessageBoxW(w: Handle, text: *const u16, title: *const u16, flags: u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(what: u32, n: *const NotifyIcon) -> i32;
}
#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(w: Handle, flags: u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

const TITLE: &str = "Neo Monitor";
const TRAY: u32 = 0x8000 + 1; // our own message, sent when the icon is clicked

// Things that have happened since the main loop last looked.
pub const MENU: u32 = 1;
pub const DISPLAY_OFF: u32 = 2;
pub const DISPLAY_ON: u32 = 4;
pub const LOCKED: u32 = 8;
pub const UNLOCKED: u32 = 16;
pub const RESUMED: u32 = 32;
pub const QUIT: u32 = 64;
const TASKBAR: u32 = 128;
static EVENTS: AtomicU32 = AtomicU32::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn note(e: u32) {
    // Opposites replace each other, so that only the latest state counts.
    let cancels = match e {
        DISPLAY_OFF => DISPLAY_ON,
        DISPLAY_ON => DISPLAY_OFF,
        LOCKED => UNLOCKED,
        UNLOCKED => LOCKED,
        _ => 0,
    };
    EVENTS.fetch_and(!cancels, Ordering::Relaxed);
    EVENTS.fetch_or(e, Ordering::Relaxed);
}

unsafe extern "system" fn window_proc(w: Handle, m: u32, a: usize, b: isize) -> isize {
    match m {
        TRAY if matches!(b as u32 & 0xFFFF, 0x202 | 0x205) => note(MENU), // left or right button up
        0x0218 => match a {
            0x12 => note(RESUMED),
            0x8013 => {
                let s = &*(b as *const PowerSetting);
                if s.which == DISPLAY_STATE {
                    note(if s.value == 0 { DISPLAY_OFF } else { DISPLAY_ON });
                }
            }
            _ => {}
        },
        0x02B1 if a == 7 => note(LOCKED),
        0x02B1 if a == 8 => note(UNLOCKED),
        0x0016 if a != 0 => note(QUIT), // Windows is shutting down or signing out
        0x0010 => {
            note(QUIT);
            return 0;
        }
        _ if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => note(TASKBAR),
        _ => {}
    }
    DefWindowProcW(w, m, a, b)
}

pub enum Item<'a> {
    Info(&'a str),
    Action(usize, &'a str),
    Tick(usize, &'a str, bool),
    Line,
}

pub struct Tray {
    window: Handle,
    icon: Handle,
    shown: bool,
    tip: String,
}

impl Tray {
    pub fn new() -> Result<Tray, String> {
        let name = wide("NeoMonitorWindow");
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WindowClass {
                style: 0,
                proc: window_proc,
                extra: [0; 2],
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                brush: null_mut(),
                menu: null(),
                name: name.as_ptr(),
            };
            RegisterClassW(&class);
            const POPUP: u32 = 0x8000_0000; // never shown
            let window = CreateWindowExW(0, name.as_ptr(), wide(TITLE).as_ptr(), POPUP, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
            if window.is_null() {
                return Err("Windows would not create the tray window".into());
            }
            // The taskbar runs without administrator rights, so allow these two messages from it.
            let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            TASKBAR_CREATED.store(taskbar, Ordering::Relaxed);
            for m in [taskbar, TRAY] {
                ChangeWindowMessageFilterEx(window, m, 1, null_mut());
            }
            RegisterPowerSettingNotification(window, &DISPLAY_STATE, 0);
            WTSRegisterSessionNotification(window, 0);
            let mut tray = Tray { window, icon: load_icon(instance), shown: false, tip: TITLE.into() };
            tray.show();
            Ok(tray)
        }
    }

    fn data(&self, flags: u32) -> NotifyIcon {
        let mut n: NotifyIcon = unsafe { std::mem::zeroed() };
        n.size = std::mem::size_of::<NotifyIcon>() as u32;
        (n.window, n.id, n.flags, n.message, n.icon) = (self.window, 1, flags, TRAY, self.icon);
        copy(&self.tip, &mut n.tip);
        n
    }

    /// Adds the icon. At sign-in the taskbar may not be ready, so this is retried until it works.
    pub fn show(&mut self) {
        if !self.shown {
            self.shown = unsafe { Shell_NotifyIconW(0, &self.data(7)) } != 0;
        }
    }

    pub fn tooltip(&mut self, text: &str) {
        if self.tip != text {
            self.tip = text.into();
            unsafe { Shell_NotifyIconW(1, &self.data(7)) };
        }
    }

    /// A standard Windows notification.
    pub fn notify(&self, text: &str) {
        let mut n = self.data(7 | 0x10);
        copy(text, &mut n.info);
        copy(TITLE, &mut n.title);
        unsafe { Shell_NotifyIconW(1, &n) };
    }

    /// Shows the menu at the pointer and returns the chosen item's number, or 0.
    pub fn menu(&self, items: &[Item]) -> usize {
        unsafe {
            let m = CreatePopupMenu();
            for i in items {
                match i {
                    Item::Info(t) => AppendMenuW(m, 0x3, 0, wide(t).as_ptr()),
                    Item::Action(id, t) => AppendMenuW(m, 0, *id, wide(t).as_ptr()),
                    Item::Tick(id, t, on) => AppendMenuW(m, if *on { 8 } else { 0 }, *id, wide(t).as_ptr()),
                    Item::Line => AppendMenuW(m, 0x800, 0, null()),
                };
            }
            let mut p = Point::default();
            GetCursorPos(&mut p);
            SetForegroundWindow(self.window); // otherwise the menu won't close when clicking away
            let chosen = TrackPopupMenu(m, 0x182, p.x, p.y, 0, self.window, null());
            PostMessageW(self.window, 0, 0, 0);
            DestroyMenu(m);
            chosen as usize
        }
    }

    /// Sleeps until `ms` pass (u32::MAX = no limit), `event` fires or Windows has news.
    /// Returns everything that has happened since the last call.
    pub fn wait(&mut self, event: Option<Handle>, ms: u32) -> u32 {
        let h = event.unwrap_or(null_mut());
        unsafe {
            const ANY_INPUT: u32 = 0x04FF;
            MsgWaitForMultipleObjectsEx(event.is_some() as u32, &h, ms, ANY_INPUT, 4);
            let mut m: Message = std::mem::zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, 1) != 0 {
                DispatchMessageW(&m);
            }
        }
        let events = EVENTS.swap(0, Ordering::Relaxed);
        if events & TASKBAR != 0 {
            self.shown = false; // Explorer restarted
        }
        self.show();
        events
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe { Shell_NotifyIconW(2, &self.data(0)) };
    }
}

fn copy(text: &str, to: &mut [u16]) {
    let last = to.len() - 1;
    for (d, s) in to[..last].iter_mut().zip(text.encode_utf16()) {
        *d = s;
    }
}

pub fn message(text: &str) {
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), wide(TITLE).as_ptr(), 0x40) };
}

/// The program's own icon, at the size the tray uses on this display.
fn load_icon(instance: Handle) -> Handle {
    const ICON: *const u16 = std::ptr::without_provenance(1); // resource number 1
    unsafe { LoadImageW(instance, ICON, 1, GetSystemMetrics(49), GetSystemMetrics(50), 0) }
}
