//! "Start at login" (XDG autostart) and an app-menu launcher, both plain .desktop files.

use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "headsetbridge.desktop";
/// Named after the window's app id, so the taskbar and dock match the window to it and show its icon.
const LAUNCHER: &str = "app.headsetbridge.desktop";
/// The window's app id, also used for the icon and the notification "desktop-entry" hint.
pub const APP_ID: &str = "app.headsetbridge";
const ICON: &str = APP_ID;

pub fn entry(exe: &Path, minimized: bool) -> String {
    let args = if minimized { " --minimized" } else { "" };
    format!(
        "[Desktop Entry]\nType=Application\nName=HeadsetBridge\nComment=Hear your phone in your PC headset\nExec=\"{}\"{args}\nIcon={ICON}\nStartupWMClass={ICON}\nTerminal=false\nCategories=AudioVideo;Audio;\nX-GNOME-Autostart-enabled=true\n",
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
    if on && is_build_output(exe) {
        return Ok(());
    }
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

/// If "start at login" is on, points it at the running binary again (it may have moved).
pub fn refresh(dir: &Path, exe: &Path) -> io::Result<()> {
    if !is_enabled(dir) || is_build_output(exe) {
        return Ok(());
    }
    let want = entry(exe, true);
    if std::fs::read_to_string(dir.join(FILE)).ok().as_deref() == Some(want.as_str()) {
        return Ok(());
    }
    std::fs::write(dir.join(FILE), want)
}

/// Keeps an app-menu launcher pointing at the running binary (rewritten if it moved).
/// A binary inside a Cargo `target/` folder: a development copy that must never own the
/// user's app-menu or autostart entry.
pub fn is_build_output(exe: &Path) -> bool {
    let c: Vec<_> = exe.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    c.windows(2).any(|w| w[0] == "target" && (w[1] == "debug" || w[1] == "release" || w[1].contains('-')))
}

pub fn install_launcher(dir: &Path, exe: &Path) -> io::Result<()> {
    if is_build_output(exe) {
        return Ok(());
    }
    let _ = std::fs::remove_file(dir.join(FILE));
    let path = dir.join(LAUNCHER);
    let want = entry(exe, false);
    if std::fs::read_to_string(&path).ok().as_deref() == Some(want.as_str()) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(path, want)
}

/// `~/.local/share/icons`
pub fn icons_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.data_dir().join("icons"))
}

/// Writes the app icon (square RGBA) as `hicolor/<size>x<size>/apps/app.headsetbridge.png`.
pub fn install_icon(icons: &Path, size: u32, rgba: &[u8]) -> io::Result<()> {
    let dir = icons.join(format!("hicolor/{size}x{size}/apps"));
    std::fs::create_dir_all(&dir)?;
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().and_then(|mut w| w.write_image_data(rgba)).map_err(io::Error::other)?;
    }
    let path = dir.join(format!("{ICON}.png"));
    if std::fs::read(&path).ok().as_deref() != Some(&buf[..]) {
        std::fs::write(path, buf)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_outputs_never_own_entries() {
        assert!(is_build_output(Path::new("/p/target/debug/hb-desktop")));
        assert!(is_build_output(Path::new("/p/target/x86_64-pc-windows-gnu/release/hb-desktop.exe")));
        assert!(!is_build_output(Path::new("/home/u/.local/bin/hb-desktop")));
        let dir = tempfile::tempdir().unwrap();
        install_launcher(dir.path(), Path::new("/p/target/debug/hb-desktop")).unwrap();
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none(), "nothing written");
    }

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
        let text = std::fs::read_to_string(dir.path().join(LAUNCHER)).unwrap();
        assert!(text.contains("Exec=\"/b/hb\"") && !text.contains("--minimized"));
    }

    #[test]
    fn launcher_matches_window_and_uses_own_icon() {
        // The taskbar finds the icon through the launcher named after the window's app id.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "old").unwrap();
        install_launcher(dir.path(), Path::new("/a/hb")).unwrap();
        let text = std::fs::read_to_string(dir.path().join(LAUNCHER)).unwrap();
        assert!(text.contains("StartupWMClass=app.headsetbridge") && text.contains("Icon=app.headsetbridge"), "{text}");
        assert!(!dir.path().join(FILE).exists(), "old launcher removed, no duplicate in the menu");
    }

    #[test]
    fn icon_png_is_written() {
        let dir = tempfile::tempdir().unwrap();
        install_icon(dir.path(), 256, &vec![255; 256 * 256 * 4]).unwrap();
        let png = std::fs::read(dir.path().join("hicolor/256x256/apps/app.headsetbridge.png")).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn refresh_follows_a_moved_binary_only_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        refresh(dir.path(), Path::new("/new/hb")).unwrap();
        assert!(!is_enabled(dir.path()), "refresh never turns it on");
        set_enabled(dir.path(), Path::new("/old/hb"), true).unwrap();
        refresh(dir.path(), Path::new("/new/hb")).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(text.contains("Exec=\"/new/hb\" --minimized"), "{text}");
    }
}
