//! Adds the icon, version details and manifest to the .exe.
//! Writes the compiled resource file directly, so no extra packages are needed.

use std::path::PathBuf;
use std::{env, fs, process::Command};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
  </windowsSettings></application>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res = out.join("app.res");
    fs::write(&res, resources()).unwrap();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        let object = out.join("app.o");
        let run = |tool: &str| {
            Command::new(tool).args(["-J", "res", "-O", "coff", "-F", "pe-x86-64", "-i"]).arg(&res).arg("-o").arg(&object).status()
        };
        let ok = run("x86_64-w64-mingw32-windres").or_else(|_| run("windres"));
        assert!(ok.expect("windres is needed for a GNU build").success(), "windres failed");
        println!("cargo:rustc-link-arg-bins={}", object.display());
    }
}

fn resources() -> Vec<u8> {
    let mut r = Vec::new();
    entry(&mut r, 0, 0, 0, &[]);
    // An .ico file is a list of pictures; Windows wants each as its own resource, plus an index.
    let ico = fs::read("assets/icon.ico").unwrap();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut index = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + i as usize * 16..][..16];
        let n = |at: usize| u32::from_le_bytes(e[at..at + 4].try_into().unwrap()) as usize;
        entry(&mut r, 3, i + 1, 0x0409, &ico[n(12)..n(12) + n(8)]);
        index.extend(&e[..12]);
        index.extend((i + 1).to_le_bytes());
    }
    entry(&mut r, 14, 1, 0x0409, &index);
    entry(&mut r, 16, 1, 0x0409, &version());
    entry(&mut r, 24, 1, 0x0409, MANIFEST.as_bytes());
    r
}

fn entry(r: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    r.extend((data.len() as u32).to_le_bytes());
    r.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, name, 0, 0, if kind == 0 { 0 } else { 0x1030 }, language, 0, 0, 0, 0] {
        r.extend(v.to_le_bytes());
    }
    r.extend(data);
    pad(r);
}

fn pad(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn version() -> Vec<u8> {
    let number = |n: &str| env::var(format!("CARGO_PKG_VERSION_{n}")).unwrap().parse::<u32>().unwrap();
    let (major, minor, patch) = (number("MAJOR"), number("MINOR"), number("PATCH"));
    let text = env::var("CARGO_PKG_VERSION").unwrap();
    let mut fixed = Vec::new();
    let (high, low) = (major << 16 | minor, patch << 16);
    for v in [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0] {
        fixed.extend(v.to_le_bytes());
    }
    let strings = [
        ("FileDescription", "Neo Monitor"),
        ("ProductName", "Neo Monitor"),
        ("FileVersion", &text),
        ("ProductVersion", &text),
        ("InternalName", "neo-monitor"),
        ("OriginalFilename", "neo-monitor.exe"),
    ];
    let table = strings.map(|(k, v)| {
        let value: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        block(k, v.len() as u16 + 1, 1, &value, &[])
    });
    let translation = block("Translation", 4, 0, &[0x09, 0x04, 0xB0, 0x04], &[]);
    block(
        "VS_VERSION_INFO",
        fixed.len() as u16,
        0,
        &fixed,
        &[
            block("StringFileInfo", 0, 1, &[], &[block("040904B0", 0, 1, &[], &table)]),
            block("VarFileInfo", 0, 1, &[], &[translation]),
        ],
    )
}

fn block(key: &str, value_len: u16, text: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend(text.to_le_bytes());
    b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    pad(&mut b);
    b.extend(value);
    for c in children {
        pad(&mut b);
        b.extend(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}
