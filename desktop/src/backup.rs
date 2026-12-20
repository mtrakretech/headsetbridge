//! Backup and restore of this PC's HeadsetBridge: settings (with your own themes), paired
//! phones, the PC's identity (so phones stay paired after a reinstall) and the notification
//! history, in one JSON file.

use std::collections::BTreeMap;
use std::path::Path;

/// Files in the config folder that a backup holds.
pub const FILES: [&str; 5] = ["settings.json", "trusted.json", "identity.der", "identity.key", "history.json"];
const KIND: &str = "headsetbridge-pc-backup";

#[derive(serde::Serialize, serde::Deserialize)]
struct Backup {
    kind: String,
    version: u32,
    app_version: String,
    /// File name → contents, hex encoded.
    files: BTreeMap<String, String>,
}

/// The backup file's contents for the config folder `dir`.
pub fn make(dir: &Path) -> Result<String, String> {
    let mut files = BTreeMap::new();
    for name in FILES {
        if let Ok(b) = std::fs::read(dir.join(name)) {
            files.insert(name.to_string(), hex::encode(b));
        }
    }
    if files.is_empty() {
        return Err("nothing to back up yet".into());
    }
    let b = Backup { kind: KIND.into(), version: 1, app_version: env!("CARGO_PKG_VERSION").into(), files };
    serde_json::to_string_pretty(&b).map_err(|e| e.to_string())
}

/// Writes a backup's files into `dir` (only the known names). Returns how many.
pub fn restore(text: &str, dir: &Path) -> Result<usize, String> {
    let b: Backup = serde_json::from_str(text).map_err(|_| "not a HeadsetBridge PC backup".to_string())?;
    if b.kind != KIND {
        return Err("not a HeadsetBridge PC backup".into());
    }
    // Decode everything first, so a broken file changes nothing.
    let mut decoded = Vec::new();
    for (name, h) in &b.files {
        if !FILES.contains(&name.as_str()) {
            continue;
        }
        decoded.push((name.clone(), hex::decode(h).map_err(|_| format!("{name} in the backup is damaged"))?));
    }
    if let Some((_, s)) = decoded.iter().find(|(n, _)| n == "settings.json") {
        serde_json::from_slice::<serde_json::Value>(s).map_err(|_| "settings in the backup are damaged".to_string())?;
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, bytes) in &decoded {
        let tmp = dir.join(format!("{name}.restore"));
        std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, dir.join(name))).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(decoded.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let a = tempfile::tempdir().unwrap();
        std::fs::write(a.path().join("settings.json"), b"{\"port\":1}").unwrap();
        std::fs::write(a.path().join("identity.key"), [0u8, 1, 2, 255]).unwrap();
        std::fs::write(a.path().join("other.txt"), b"not included").unwrap();
        let text = make(a.path()).unwrap();
        let b = tempfile::tempdir().unwrap();
        assert_eq!(restore(&text, b.path()).unwrap(), 2);
        assert_eq!(std::fs::read(b.path().join("identity.key")).unwrap(), vec![0u8, 1, 2, 255]);
        assert!(!b.path().join("other.txt").exists());
    }

    #[test]
    fn bad_input_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        assert!(restore("{}", d.path()).is_err());
        assert!(restore("hello", d.path()).is_err());
        let bad = r#"{"kind":"headsetbridge-pc-backup","version":1,"app_version":"x","files":{"settings.json":"7b","identity.key":"zz"}}"#;
        assert!(restore(bad, d.path()).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        assert!(make(d.path()).is_err(), "empty folder");
    }
}
