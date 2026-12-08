//! "Start at login" (XDG autostart) and an app-menu launcher, both plain .desktop files.

use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "headsetbridge.desktop";

pub fn entry(exe: &Path, minimized: bool) -> String {
    let args = if minimized { " --minimized" } else { "" };
    format!(
        "[Desktop Entry]\nType=Application\nName=HeadsetBridge\nComment=Hear your phone in your PC headset\nExec=\"{}\"{args}\nIcon=audio-headphones\nTerminal=false\nCategories=AudioVideo;Audio;\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    )
}

/// `~/.config/autostart`
pub fn autostart_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.config_dir().join("autostart"))
}

/// `~/.local/share/applications`
pub fn applications_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.data_dir().join("applications"))
}

pub fn is_enabled(dir: &Path) -> bool {
    dir.join(FILE).exists()
}

pub fn set_enabled(dir: &Path, exe: &Path, on: bool) -> io::Result<()> {
    let path = dir.join(FILE);
    if on {
        std::fs::create_dir_all(dir)?;
        std::fs::write(path, entry(exe, true))
    } else {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Keeps an app-menu launcher pointing at the running binary (rewritten if it moved).
pub fn install_launcher(dir: &Path, exe: &Path) -> io::Result<()> {
    let path = dir.join(FILE);
    let want = entry(exe, false);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(want.as_str()) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(path, want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_file_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let exe = Path::new("/opt/hb/hb-desktop");
        assert!(!is_enabled(dir.path()));
        set_enabled(dir.path(), exe, true).unwrap();
        assert!(is_enabled(dir.path()));
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("Exec=\"/opt/hb/hb-desktop\" --minimized"));
        set_enabled(dir.path(), exe, false).unwrap();
        assert!(!is_enabled(dir.path()));
        set_enabled(dir.path(), exe, false).unwrap();
    }

    #[test]
    fn launcher_tracks_binary_path() {
        let dir = tempfile::tempdir().unwrap();
        install_launcher(dir.path(), Path::new("/a/hb")).unwrap();
        install_launcher(dir.path(), Path::new("/b/hb")).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("Exec=\"/b/hb\"") && !text.contains("--minimized"));
    }
}
