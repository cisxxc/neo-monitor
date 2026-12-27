//! USB connection to the Neo, using Windows' own HID support.

use crate::deck::{parse_buttons, Port, BUTTONS};
use crate::win::{wide, Handle};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const HID_INTERFACE: Guid = Guid(0x4D1E_55B2, 0xF16F, 0x11CF, [0x88, 0xCB, 0, 0x11, 0x11, 0, 0, 0x30]);
/// Elgato's vendor number and the Neo's product number.
const NEO: &str = "vid_0fd9&pid_009a";

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u64,
    event: Handle,
}
impl Overlapped {
    fn new() -> Result<Overlapped, String> {
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(last_error("CreateEvent"));
        }
        Ok(Overlapped { internal: 0, internal_high: 0, offset: 0, event })
    }
}
impl Drop for Overlapped {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.event) };
    }
}

#[repr(C)]
#[derive(Default)]
struct Caps {
    usage: [u16; 2],
    input_len: u16,
    output_len: u16,
    feature_len: u16,
    rest: [u16; 27],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *const c_void, disp: u32, flags: u32, tmpl: Handle) -> Handle;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn CreateEventW(sec: *const c_void, manual: i32, set: i32, name: *const u16) -> Handle;
    fn ReadFile(h: Handle, buf: *mut u8, len: u32, got: *mut u32, ov: *mut Overlapped) -> i32;
    fn WriteFile(h: Handle, buf: *const u8, len: u32, put: *mut u32, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(h: Handle, ov: *mut Overlapped, n: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> i32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
}
#[link(name = "hid")]
extern "system" {
    fn HidD_GetPreparsedData(h: Handle, data: *mut *mut c_void) -> u8;
    fn HidD_FreePreparsedData(data: *mut c_void) -> u8;
    fn HidP_GetCaps(data: *mut c_void, caps: *mut Caps) -> i32;
    fn HidD_SetFeature(h: Handle, buf: *const u8, len: u32) -> u8;
}
#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(len: *mut u32, class: *const Guid, device: *const u16, flags: u32) -> u32;
    fn CM_Get_Device_Interface_ListW(class: *const Guid, device: *const u16, buf: *mut u16, len: u32, flags: u32) -> u32;
}

const ERROR_IO_INCOMPLETE: u32 = 996;
const ERROR_IO_PENDING: u32 = 997;

fn last_error(what: &str) -> String {
    format!("{what} failed (Windows error {})", unsafe { GetLastError() })
}

/// The device path of the first Neo that is plugged in.
fn find() -> Option<String> {
    unsafe {
        let mut len = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &HID_INTERFACE, null(), 0) != 0 || len == 0 {
            return None;
        }
        // A little extra room, in case something is plugged in between the two calls.
        let mut list = vec![0u16; len as usize + 1024];
        if CM_Get_Device_Interface_ListW(&HID_INTERFACE, null(), list.as_mut_ptr(), list.len() as u32, 0) != 0 {
            return None;
        }
        list.split(|c| *c == 0)
            .map(String::from_utf16_lossy)
            .find(|p| p.to_ascii_lowercase().contains(NEO))
    }
}

/// Lengths of the input, output and feature reports.
fn report_sizes(h: Handle) -> Result<(usize, usize, usize), String> {
    unsafe {
        let mut data = null_mut();
        if HidD_GetPreparsedData(h, &mut data) == 0 {
            return Err(last_error("reading the deck's description"));
        }
        let mut caps = Caps::default();
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        if status != 0x0011_0000 {
            return Err(format!("unexpected deck description ({status:#x})"));
        }
        Ok((caps.input_len as usize, caps.output_len as usize, caps.feature_len as usize))
    }
}

struct File(Handle);
impl Drop for File {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub struct Hid {
    // Boxed because Windows writes to these while a read is waiting, so they must not move.
    reading: Box<Overlapped>,
    input: Box<[u8]>,
    writing: Box<Overlapped>,
    read_active: bool,
    file: File,
}

impl Hid {
    /// Ok(None) means no Neo is plugged in.
    pub fn open() -> Result<Option<Hid>, String> {
        let Some(path) = find() else { return Ok(None) };
        let name = wide(&path);
        const READ_WRITE: u32 = 0xC000_0000;
        const OVERLAPPED: u32 = 0x4000_0000;
        let h = unsafe { CreateFileW(name.as_ptr(), READ_WRITE, 3, null(), 3, OVERLAPPED, null_mut()) };
        if h as isize == -1 {
            return Err(last_error("opening the deck"));
        }
        let file = File(h);
        let (input, output, feature) = report_sizes(h)?;
        if output != 1024 || feature != 32 || input < 4 + BUTTONS {
            return Err(format!("unexpected report sizes: in {input}, out {output}, feature {feature}"));
        }
        let mut hid = Hid {
            reading: Box::new(Overlapped::new()?),
            input: vec![0; input].into(),
            writing: Box::new(Overlapped::new()?),
            read_active: false,
            file,
        };
        hid.start_read()?;
        Ok(Some(hid))
    }

    fn start_read(&mut self) -> Result<(), String> {
        let (buf, len) = (self.input.as_mut_ptr(), self.input.len() as u32);
        let ok = unsafe { ReadFile(self.file.0, buf, len, null_mut(), &mut *self.reading) };
        if ok == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return Err(last_error("reading buttons"));
        }
        self.read_active = true;
        Ok(())
    }

    /// Windows signals this when a button changes or the deck is unplugged.
    pub fn event(&self) -> Handle {
        self.reading.event
    }

    /// The next button report, if one has arrived. Never waits.
    pub fn buttons(&mut self) -> Result<Option<[bool; BUTTONS]>, String> {
        loop {
            let mut n = 0;
            if unsafe { GetOverlappedResult(self.file.0, &mut *self.reading, &mut n, 0) } == 0 {
                if unsafe { GetLastError() } == ERROR_IO_INCOMPLETE {
                    return Ok(None);
                }
                self.read_active = false;
                return Err(last_error("reading buttons"));
            }
            self.read_active = false;
            let state = parse_buttons(&self.input[..(n as usize).min(self.input.len())]);
            self.start_read()?;
            if state.is_some() {
                return Ok(state);
            }
        }
    }
}

impl Port for Hid {
    fn write(&mut self, report: &[u8; 1024]) -> Result<(), String> {
        unsafe {
            let ov = &mut *self.writing as *mut Overlapped;
            if WriteFile(self.file.0, report.as_ptr(), 1024, null_mut(), ov) == 0 {
                if GetLastError() != ERROR_IO_PENDING {
                    return Err(last_error("sending a picture"));
                }
                if WaitForSingleObject((*ov).event, 1000) != 0 {
                    // Stuck: cancel, and wait for Windows to let go of the buffer.
                    CancelIoEx(self.file.0, ov);
                    GetOverlappedResult(self.file.0, ov, &mut 0, 1);
                    return Err("the deck stopped responding".into());
                }
            }
            let mut n = 0;
            if GetOverlappedResult(self.file.0, ov, &mut n, 0) == 0 {
                return Err(last_error("sending a picture"));
            }
        }
        Ok(())
    }

    fn feature(&mut self, report: &[u8; 32]) -> Result<(), String> {
        if unsafe { HidD_SetFeature(self.file.0, report.as_ptr(), 32) } == 0 {
            return Err(last_error("sending a setting"));
        }
        Ok(())
    }
}

impl Drop for Hid {
    fn drop(&mut self) {
        if self.read_active {
            unsafe {
                CancelIoEx(self.file.0, &mut *self.reading);
                GetOverlappedResult(self.file.0, &mut *self.reading, &mut 0, 1);
            }
        }
    }
}
