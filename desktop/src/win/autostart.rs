//! Windows: "Start at login" via HKCU\Software\Microsoft\Windows\CurrentVersion\Run.
//! The `dir` arguments mirror the Linux API and are ignored here.

use std::io;
use std::path::{Path, PathBuf};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

#[allow(dead_code)]
pub const APP_ID: &str = "app.headsetbridge";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "HeadsetBridge";

pub fn command(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

pub fn autostart_dir() -> Option<PathBuf> {
    Some(PathBuf::from(RUN))
}

pub fn applications_dir() -> Option<PathBuf> {
    None
}

pub fn icons_dir() -> Option<PathBuf> {
    None
}

fn run_key(write: bool) -> io::Result<RegKey> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if write { hkcu.create_subkey(RUN).map(|(k, _)| k) } else { hkcu.open_subkey(RUN) }
}

pub fn is_enabled(_dir: &Path) -> bool {
    run_key(false).and_then(|k| k.get_value::<String, _>(VALUE)).is_ok()
}

pub fn set_enabled(_dir: &Path, exe: &Path, on: bool) -> io::Result<()> {
    if is_build_output(exe) {
        return Ok(());
    }
    let k = run_key(true)?;
    if on {
        k.set_value(VALUE, &command(exe))
    } else {
        match k.delete_value(VALUE) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// If "start at login" is on, points it at the running exe again (it may have moved).
pub fn refresh(dir: &Path, exe: &Path) -> io::Result<()> {
    if !is_enabled(dir) || is_build_output(exe) {
        return Ok(());
    }
    let want = command(exe);
    if run_key(false).and_then(|k| k.get_value::<String, _>(VALUE)).ok().as_deref() == Some(want.as_str()) {
        return Ok(());
    }
    run_key(true)?.set_value(VALUE, &want)
}

pub fn install_launcher(_dir: &Path, _exe: &Path) -> io::Result<()> {
    Ok(())
}

pub fn install_icon(_icons: &Path, _size: u32, _rgba: &[u8]) -> io::Result<()> {
    Ok(())
}

/// A binary inside a Cargo `target\` folder: a development copy that must never own the
/// user's start-with-Windows entry.
pub fn is_build_output(exe: &Path) -> bool {
    let c: Vec<_> = exe.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    c.windows(2).any(|w| w[0] == "target" && (w[1] == "debug" || w[1] == "release" || w[1].contains('-')))
}
