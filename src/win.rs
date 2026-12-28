//! The handful of Windows calls the program needs.

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

pub type Handle = *mut c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}
impl FileTime {
    fn ticks(self) -> u64 {
        (self.high as u64) << 32 | self.low as u64
    }
}

#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    length: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    rest: [u64; 5],
}

#[repr(C)]
#[derive(Default)]
struct ProcessMemory {
    cb: u32,
    page_faults: u32,
    counters: [usize; 8],
    private_usage: usize,
}

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn GetProcessTimes(p: Handle, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
    fn K32GetProcessMemoryInfo(p: Handle, info: *mut ProcessMemory, cb: u32) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *const c_void, disp: u32, flags: u32, tmpl: Handle) -> Handle;
    fn DeviceIoControl(h: Handle, code: u32, i: *const c_void, il: u32, o: *mut c_void, ol: u32, ret: *mut u32, ov: *mut c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn CreateMutexW(sec: *const SecurityAttributes, owner: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn ReleaseMutex(h: Handle) -> i32;
    fn LocalFree(p: *mut c_void) -> *mut c_void;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(m: Handle, name: *const c_char) -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(s: *const u16, rev: u32, out: *mut *mut c_void, size: *mut u32) -> i32;
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(hwnd: Handle, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Starts this program again with a Windows administrator prompt. False if declined.
pub fn relaunch_as_admin(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (verb, exe, args) = (wide("runas"), wide(&exe.to_string_lossy()), wide(args));
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), exe.as_ptr(), args.as_ptr(), null(), 1) > 32 }
}

/// Reads a text value from HKEY_LOCAL_MACHINE.
pub fn registry_text(key: &str, value: &str) -> Option<String> {
    const HKLM: isize = 0x8000_0002u32 as i32 as isize;
    const STRINGS_ONLY_64BIT: u32 = 0x2 | 0x0001_0000;
    let mut buf = [0u16; 256];
    let mut len = std::mem::size_of_val(&buf) as u32;
    let (key, value) = (wide(key), wide(value));
    let err = unsafe {
        RegGetValueW(HKLM, key.as_ptr(), value.as_ptr(), STRINGS_ONLY_64BIT, null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    if err != 0 {
        return None;
    }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]).trim().to_string()).filter(|s| !s.is_empty())
}

/// Overall CPU usage between calls.
#[derive(Default)]
pub struct CpuUsage {
    last: Option<(u64, u64)>,
}
impl CpuUsage {
    pub fn update(&mut self) -> Option<f32> {
        let (mut idle, mut kernel, mut user) = Default::default();
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        // Windows counts idle time inside kernel time.
        let now = (idle.ticks(), kernel.ticks() + user.ticks());
        let (idle0, all0) = self.last.replace(now)?;
        let all = now.1.saturating_sub(all0);
        let idle = now.0.saturating_sub(idle0);
        (all > 0).then(|| (100.0 * (1.0 - idle as f64 / all as f64)).clamp(0.0, 100.0) as f32)
    }
}

/// (used, total) physical memory in GB (1024-based, like Task Manager).
pub fn ram() -> Option<(f32, f32)> {
    let mut m = MemoryStatusEx { length: std::mem::size_of::<MemoryStatusEx>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    let gb = |b: u64| (b as f64 / (1u64 << 30) as f64) as f32;
    Some((gb(m.total_phys - m.avail_phys), gb(m.total_phys)))
}

/// This program's own private memory (MB) and total CPU time used (seconds).
pub fn own_cost() -> (f32, f64) {
    unsafe {
        let p = GetCurrentProcess();
        let mut m = ProcessMemory { cb: std::mem::size_of::<ProcessMemory>() as u32, ..Default::default() };
        K32GetProcessMemoryInfo(p, &mut m, m.cb);
        let (mut c, mut e, mut k, mut u) = Default::default();
        GetProcessTimes(p, &mut c, &mut e, &mut k, &mut u);
        // counters[6] is the commit charge, the same figure on Windows; use it if the newer field is empty.
        (m.private_usage.max(m.counters[6]) as f32 / 1_048_576.0, (k.ticks() + u.ticks()) as f64 / 1e7)
    }
}

/// An open device handle that closes itself.
pub struct Device(Handle);
impl Device {
    pub fn open(path: &str) -> Result<Device, u32> {
        let path = wide(path);
        let h = unsafe { CreateFileW(path.as_ptr(), 0xC000_0000, 3, null(), 3, 0x80, null_mut()) };
        if h as isize == -1 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(Device(h))
        }
    }

    /// Returns the number of bytes written to `output`, or the Windows error code.
    pub fn control(&self, code: u32, input: &[u8], output: &mut [u64]) -> Result<usize, u32> {
        let mut returned = 0;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                if output.is_empty() { null_mut() } else { output.as_mut_ptr().cast() },
                std::mem::size_of_val(output) as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(returned as usize)
        }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The system-wide lock that hardware monitors share so they don't talk over each other.
pub struct PciLock(Handle);
pub struct PciGuard<'a>(&'a PciLock);
impl PciLock {
    pub fn new() -> Result<PciLock, u32> {
        let name = wide("Global\\Access_PCI");
        unsafe {
            let h = OpenMutexW(0x0010_0000, 0, name.as_ptr()); // SYNCHRONIZE
            if !h.is_null() {
                return Ok(PciLock(h));
            }
            // First one here: create it so that other monitors can open it too.
            let mut sd = null_mut();
            let sddl = wide("D:(A;;GA;;;WD)");
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut sd, null_mut()) == 0 {
                return Err(GetLastError());
            }
            let sa = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, descriptor: sd, inherit: 0 };
            let h = CreateMutexW(&sa, 0, name.as_ptr());
            let err = GetLastError();
            LocalFree(sd);
            if h.is_null() { Err(err) } else { Ok(PciLock(h)) }
        }
    }

    pub fn take(&self, ms: u32) -> Option<PciGuard<'_>> {
        // 0 = acquired, 0x80 = acquired from a program that exited while holding it.
        matches!(unsafe { WaitForSingleObject(self.0, ms) }, 0 | 0x80).then_some(PciGuard(self))
    }
}
impl Drop for PciGuard<'_> {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0 .0) };
    }
}
impl Drop for PciLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// A DLL loaded from System32 only, so a stray copy beside the program is never used.
pub struct Library(Handle);
impl Library {
    pub fn system(name: &str) -> Option<Library> {
        let name = wide(name);
        let h = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), 0x800) };
        (!h.is_null()).then_some(Library(h))
    }
    /// `name` must end with a zero byte.
    pub fn find(&self, name: &[u8]) -> Option<*mut c_void> {
        assert_eq!(name.last(), Some(&0));
        let p = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) };
        (!p.is_null()).then_some(p)
    }
}

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(t: *mut SystemTime);
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(h: Handle, e: *mut ProcessEntry) -> i32;
    fn Process32NextW(h: Handle, e: *mut ProcessEntry) -> i32;
}

/// Local date and time, plus milliseconds into the second.
pub fn clock() -> (crate::screen::Clock, u32) {
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    let clock = crate::screen::Clock {
        year: t.year,
        month: t.month,
        weekday: t.weekday,
        day: t.day,
        hour: t.hour,
        minute: t.minute,
        second: t.second,
    };
    (clock, t.ms as u32)
}

pub fn is_running(exe: &str) -> bool {
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0);
        if snap as isize == -1 {
            return false;
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        let mut found = false;
        while more && !found {
            let end = e.exe.iter().position(|c| *c == 0).unwrap_or(260);
            found = String::from_utf16_lossy(&e.exe[..end]).eq_ignore_ascii_case(exe);
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn SetProcessInformation(p: Handle, class: u32, info: *const c_void, len: u32) -> i32;
}
#[link(name = "secur32")]
extern "system" {
    fn GetUserNameExW(format: u32, buf: *mut u16, len: *mut u32) -> u8;
}

pub fn system_folder() -> String {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), 260) } as usize;
    String::from_utf16_lossy(&buf[..n.min(260)])
}

/// The signed-in user as COMPUTER\name.
pub fn user_name() -> Option<String> {
    let mut buf = [0u16; 256];
    let mut len = 256;
    (unsafe { GetUserNameExW(2, buf.as_mut_ptr(), &mut len) } != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// Asks Windows to run this program at the most efficient speed, and to leave no crash reports.
pub fn be_quiet() {
    // Version 1, then "control" and "on" for: efficient speed (1), ignore precise-timer requests (4).
    let efficient = [1u32, 5, 5];
    unsafe {
        SetErrorMode(3);
        SetProcessInformation(GetCurrentProcess(), 4, efficient.as_ptr().cast(), 12);
    }
}

/// True for the first copy of the program to ask. The mark lasts until that copy exits.
pub fn only_copy() -> bool {
    unsafe {
        CreateMutexW(null(), 0, wide("Local\\NeoMonitor").as_ptr());
        GetLastError() != 183
    }
}
