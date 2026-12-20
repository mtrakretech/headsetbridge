//! Desktop settings, persisted as JSON in the user's config dir.

use hb_core::audio::LatencyMode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_PORT: u16 = 47820;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub port: u16,
    /// Keyed by phone fingerprint hex; 0.0..=4.0 (hb_core::audio::MAX_VOLUME).
    pub volume_per_phone: HashMap<String, f32>,
    pub latency_mode: LatencyMode,
    /// Phones muted on this PC (fingerprint hex).
    pub muted_phones: Vec<String>,
    /// Pause the PC's media players while a phone plays; resume them after.
    pub pause_pc_media: bool,
    /// Ask phones to pause their media while the PC's own media plays.
    pub pause_phone_when_pc_plays: bool,
    /// Closing the window keeps HeadsetBridge running in the tray. Off by default: the X quits.
    /// Stored under a new name so the old `close_to_tray: true` saved by earlier versions
    /// does not carry over.
    #[serde(rename = "keep_running_on_close")]
    pub close_to_tray: bool,
    /// Announce this PC on the network so phones find it automatically.
    pub discoverable: bool,
    /// Show phone notifications as desktop notifications.
    pub notify_desktop: bool,
    /// Play a soft chime in the headset for phone notifications.
    pub notify_sound: bool,
    /// Ring in the headset while the phone has an incoming call.
    pub ring_on_calls: bool,
    /// While sending PC sound to a phone, silence the PC's own output.
    pub mute_pc_while_sending: bool,
    /// When a phone connects, resume sending PC sound if the phone asks for it automatically.
    /// Off by default: PC sound starts only when the user turns it on after connecting.
    pub share_pc_on_connect: bool,
    /// Colors, transparency and shape of the app.
    pub look: crate::theme::Look,
    /// Loudness of the chime and call ring in the headset, 0.0..=1.0.
    pub alert_volume: f32,
    /// Volume a newly paired phone starts at, 0.0..=4.0 (hb_core::audio::MAX_VOLUME).
    pub default_volume: f32,
    /// Look for a new version on GitHub when the app starts.
    pub check_updates: bool,
    /// Download a new version in the background as soon as it is found (installs only on click).
    pub auto_download_updates: bool,
    /// Interface zoom, 0.7..=2.0 (Ctrl +, Ctrl -, Ctrl 0).
    pub ui_scale: f32,
    /// UI font: "Inter" (bundled), "System" (the desktop's own), "Ubuntu" or "Mono".
    pub ui_font: String,
    /// Look of the live sound animation on phone cards.
    pub wave_style: crate::wave::WaveStyle,
    /// Name phones see for this PC. Empty = the computer's own name (hostname).
    /// Older settings files have no such key and keep the computer's name.
    pub pc_name: String,
    /// Where the window was last: size, position and maximized, restored when it opens.
    pub window: Option<WinGeom>,
    /// Themes the user saved from the editor, by name.
    pub custom_themes: Vec<crate::theme::Look>,
    /// Desktop notifications stay on screen until dismissed.
    pub notify_persistent: bool,
    /// Quiet hours: no popups or chimes between these times (minutes after midnight).
    pub quiet_hours: bool,
    pub quiet_start: u16,
    pub quiet_end: u16,
    /// Calls still ring during quiet hours.
    pub quiet_allow_calls: bool,
    /// Phone apps whose notifications are not shown on the PC.
    pub blocked_apps: Vec<String>,
    /// Days of notification history to keep (0 = keep none).
    pub history_days: u32,
    /// Equalizer, normalizer and output device per phone (fingerprint hex).
    pub sound_per_phone: HashMap<String, crate::dsp::SoundSettings>,
    /// Warn on the PC when a phone's battery drops to this percent (0 = off).
    pub low_battery_warn: u8,
    /// The keyboard's media keys control the phone's player (Linux: shown as a media player).
    pub media_keys: bool,
    /// Copy on one device, paste on the other (text). Off unless turned on.
    pub clipboard_sync: bool,
    /// Phones may send files to this PC (saved in Downloads/HeadsetBridge).
    pub accept_files: bool,
    /// System-wide Ctrl+Alt shortcuts for the phone (the desktop asks once).
    pub global_hotkeys: bool,
    /// Switch between `light_theme` and `dark_theme` with the system's light/dark mode.
    pub follow_system: bool,
    pub light_theme: String,
    pub dark_theme: String,
}

/// Window size and position in screen points (not affected by the interface size).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WinGeom {
    pub w: f32,
    pub h: f32,
    /// Top-left corner; `None` where the desktop doesn't tell apps (Wayland).
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            volume_per_phone: HashMap::new(),
            latency_mode: LatencyMode::Balanced,
            muted_phones: Vec::new(),
            pause_pc_media: true,
            pause_phone_when_pc_plays: true,
            close_to_tray: false,
            discoverable: true,
            notify_desktop: true,
            notify_sound: true,
            ring_on_calls: true,
            mute_pc_while_sending: true,
            share_pc_on_connect: false,
            look: crate::theme::Look::default(),
            alert_volume: 0.7,
            default_volume: 1.0,
            check_updates: true,
            auto_download_updates: true,
            ui_scale: 1.0,
            ui_font: "Inter".into(),
            wave_style: crate::wave::WaveStyle::Bars,
            pc_name: String::new(),
            window: None,
            custom_themes: Vec::new(),
            notify_persistent: false,
            quiet_hours: false,
            quiet_start: 22 * 60,
            quiet_end: 7 * 60,
            quiet_allow_calls: true,
            blocked_apps: Vec::new(),
            history_days: 7,
            sound_per_phone: HashMap::new(),
            low_battery_warn: 15,
            media_keys: true,
            clipboard_sync: false,
            accept_files: true,
            global_hotkeys: false,
            follow_system: false,
            light_theme: "Paper".into(),
            dark_theme: "Midnight".into(),
        }
    }
}

impl Settings {
    /// Missing or unreadable settings fall back to defaults.
    pub fn load(path: &Path) -> Settings {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        // Write a temporary file and rename it over the old one, so a crash or power cut
        // mid-write never leaves a half-written file (which would reset every setting).
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }
}

/// `~/.config/headsetbridge` on Linux (settings, identity, trusted devices).
pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("app", "headsetbridge", "HeadsetBridge")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".headsetbridge"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hb_core::audio::LatencyMode;

    #[test]
    fn window_place_and_own_themes_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        let mut s = Settings { window: Some(WinGeom { w: 900.0, h: 640.0, x: Some(2000.0), y: Some(120.0), maximized: false }), ..Default::default() };
        let mut mine = crate::theme::preset("Ocean").unwrap();
        mine.preset = "My blue".into();
        s.custom_themes.push(mine.clone());
        s.save(&path).unwrap();
        let back = Settings::load(&path);
        assert_eq!(back.window, s.window);
        assert_eq!(back.custom_themes, vec![mine]);
        // Settings from older versions have neither and still load.
        std::fs::write(&path, r#"{"port":47820}"#).unwrap();
        let old = Settings::load(&path);
        assert!(old.window.is_none() && old.custom_themes.is_empty());
    }

    #[test]
    fn settings_defaults_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let s = Settings::load(&path);
        assert_eq!(s.port, 47820);
        assert_eq!(s.latency_mode, LatencyMode::Balanced);
        assert!(s.volume_per_phone.is_empty());
        let mut s = s;
        s.volume_per_phone.insert("abcd".into(), 0.5);
        s.latency_mode = LatencyMode::Low;
        s.save(&path).unwrap();
        let back = Settings::load(&path);
        assert_eq!(back.volume_per_phone.get("abcd"), Some(&0.5));
        assert_eq!(back.latency_mode, LatencyMode::Low);
    }

    #[test]
    fn old_settings_file_gets_new_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"port":47820,"volume_per_phone":{},"latency_mode":"Low"}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.latency_mode, LatencyMode::Low);
        assert!(s.pause_pc_media && s.pause_phone_when_pc_plays && s.discoverable);
        assert!(!s.close_to_tray, "the X quits unless the user opts in");
        assert!(s.muted_phones.is_empty());
        assert!(s.notify_desktop && s.notify_sound && s.ring_on_calls && s.mute_pc_while_sending);
        assert!(!s.share_pc_on_connect, "PC sound must not start by itself on connect");
        assert_eq!(s.look.preset, "Midnight");
        assert_eq!(s.alert_volume, 0.7);
        assert_eq!(s.default_volume, 1.0);
        assert!(s.check_updates);
        assert!(s.auto_download_updates);
        assert_eq!(s.ui_scale, 1.0);
        assert_eq!(s.ui_font, "Inter");
    }

    #[test]
    fn old_close_to_tray_value_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"close_to_tray":true}"#).unwrap();
        assert!(!Settings::load(&path).close_to_tray, "earlier versions saved true for everyone");
        let s = Settings { close_to_tray: true, ..Settings::default() };
        s.save(&path).unwrap();
        assert!(Settings::load(&path).close_to_tray, "an explicit opt-in is kept");
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(Settings::load(&path).port, 47820);
    }
}
