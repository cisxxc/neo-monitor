//! "Start with Windows": a Task Scheduler entry that starts the installed copy at sign-in.
//!
//! The program runs as administrator, so only the copy in Program Files may start by itself:
//! ordinary programs can't replace it there, as they could in a folder such as Downloads.

use crate::win;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const NAME: &str = "Neo Monitor";
const NO_WINDOW: u32 = 0x0800_0000;

fn program_files() -> Option<PathBuf> {
    win::registry_text(r"SOFTWARE\Microsoft\Windows\CurrentVersion", "ProgramFilesDir").map(PathBuf::from)
}

fn schtasks(args: &[&str]) -> Result<(), String> {
    let exe = PathBuf::from(win::system_folder()).join("schtasks.exe");
    let out = Command::new(exe).args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn starts_with_windows() -> bool {
    PathBuf::from(win::system_folder()).join("Tasks").join(NAME).exists()
}

pub fn turn_on() -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let lower = |p: PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
    if !program_files().is_some_and(|p| lower(me.clone()).starts_with(lower(p))) {
        return Err("Only the installed version can start with Windows. Run the Neo Monitor installer first.".into());
    }
    let user = win::user_name().ok_or("Your Windows user name could not be read")?;
    let xml = me.with_file_name("task.xml");
    let text: Vec<u8> = std::iter::once(0xFEFF)
        .chain(task(&user, &me.to_string_lossy()).encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&xml, text).map_err(|e| format!("Could not write {}: {e}", xml.display()))?;
    let result = schtasks(&["/Create", "/TN", NAME, "/XML", &xml.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&xml);
    result
}

pub fn turn_off() -> Result<(), String> {
    if !starts_with_windows() {
        return Ok(());
    }
    schtasks(&["/Delete", "/TN", NAME, "/F"])
}

fn task(user: &str, exe: &str) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (user, exe) = (safe(user), safe(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts the Stream Deck Neo hardware monitor</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>6</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>
"#
    )
}

/// Opens the settings file in Notepad, creating it first if needed.
pub fn open_settings(path: &PathBuf) -> Result<(), String> {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, crate::settings::DEFAULT_FILE.replace('\n', "\r\n")).map_err(|e| e.to_string())?;
    }
    // Going through Explorer means Notepad doesn't inherit administrator rights.
    let explorer = win::registry_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "SystemRoot").unwrap_or(r"C:\Windows".into());
    Command::new(PathBuf::from(explorer).join("explorer.exe")).arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}
