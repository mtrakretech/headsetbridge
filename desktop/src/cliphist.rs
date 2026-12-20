//! Clipboard history on the PC: text and pictures copied here or on a phone, with pins.
//! Kept in the config folder (cliphist.json, pictures in clips/).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Text, or empty for a picture.
    pub text: String,
    /// Picture file name inside clips/ (PNG).
    #[serde(default)]
    pub image: Option<String>,
    /// Unix seconds.
    pub at: u64,
    /// Came from a phone (else copied on this PC).
    pub from_phone: bool,
    #[serde(default)]
    pub pinned: bool,
}

impl Entry {
    pub fn link(&self) -> Option<String> {
        first_link(&self.text)
    }
    pub fn image_path(&self) -> Option<PathBuf> {
        self.image.as_ref().map(|n| dir().join(n))
    }
}

pub const MAX: usize = 200;

pub fn first_link(text: &str) -> Option<String> {
    let start = text.find("https://").or_else(|| text.find("http://"))?;
    let rest = &text[start..];
    let end = rest.find(|c: char| c.is_whitespace() || "<>\"'".contains(c)).unwrap_or(rest.len());
    Some(rest[..end].trim_end_matches(['.', ',', ')', ']']).to_string())
}

fn dir() -> PathBuf {
    crate::settings::config_dir().join("clips")
}
fn file() -> PathBuf {
    crate::settings::config_dir().join("cliphist.json")
}
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Default)]
pub struct History {
    items: Arc<Mutex<Vec<Entry>>>,
}

impl History {
    pub fn load() -> History {
        let items: Vec<Entry> = std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let h = History::default();
        *h.items.lock().unwrap() = items;
        h
    }

    pub fn list(&self) -> Vec<Entry> {
        let mut v = self.items.lock().unwrap().clone();
        v.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.at.cmp(&a.at)).then(b.id.cmp(&a.id)));
        v
    }

    pub fn add_text(&self, text: &str, from_phone: bool) {
        if text.trim().is_empty() {
            return;
        }
        self.edit(|v| {
            let old = v.iter().position(|e| e.image.is_none() && e.text == text).map(|i| v.remove(i));
            let id = old.as_ref().map(|e| e.id).unwrap_or_else(hb_core::files::new_id);
            v.push(Entry {
                id,
                text: text.to_string(),
                image: None,
                at: now(),
                from_phone: old.as_ref().map(|e| e.from_phone).unwrap_or(from_phone),
                pinned: old.is_some_and(|e| e.pinned),
            });
        });
    }

    pub fn add_png(&self, png: &[u8], from_phone: bool) {
        use sha2::Digest;
        let name = format!("{}.png", hex::encode(&sha2::Sha256::digest(png)[..12]));
        let _ = std::fs::create_dir_all(dir());
        let path = dir().join(&name);
        if !path.exists() && std::fs::write(&path, png).is_err() {
            return;
        }
        self.edit(|v| {
            let old = v.iter().position(|e| e.image.as_deref() == Some(&name)).map(|i| v.remove(i));
            v.push(Entry {
                id: old.as_ref().map(|e| e.id).unwrap_or_else(hb_core::files::new_id),
                text: String::new(),
                image: Some(name.clone()),
                at: now(),
                from_phone,
                pinned: old.is_some_and(|e| e.pinned),
            });
        });
    }

    pub fn toggle_pin(&self, id: u64) {
        self.edit(|v| v.iter_mut().filter(|e| e.id == id).for_each(|e| e.pinned = !e.pinned));
    }

    pub fn set_text(&self, id: u64, text: String) {
        self.edit(|v| v.iter_mut().filter(|e| e.id == id).for_each(|e| e.text = text.clone()));
    }

    pub fn remove(&self, id: u64) {
        self.edit(|v| v.retain(|e| e.id != id));
    }

    pub fn clear_unpinned(&self) {
        self.edit(|v| v.retain(|e| e.pinned));
    }

    fn edit(&self, f: impl FnOnce(&mut Vec<Entry>)) {
        let mut v = self.items.lock().unwrap();
        f(&mut v);
        // Oldest unpinned go first when over the limit.
        v.sort_by_key(|e| std::cmp::Reverse(e.at));
        let mut loose = 0;
        v.retain(|e| {
            if e.pinned {
                return true;
            }
            loose += 1;
            loose <= MAX
        });
        // Pictures no entry uses any more.
        let used: std::collections::HashSet<String> = v.iter().filter_map(|e| e.image.clone()).collect();
        if let Ok(rd) = std::fs::read_dir(dir()) {
            for f in rd.flatten() {
                let n = f.file_name().to_string_lossy().to_string();
                if !used.contains(&n) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        let _ = std::fs::create_dir_all(crate::settings::config_dir());
        let _ = std::fs::write(file(), serde_json::to_string(&*v).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_and_trimmed() {
        assert_eq!(first_link("see https://a.b/c?d=1, ok").as_deref(), Some("https://a.b/c?d=1"));
        assert_eq!(first_link("(http://x.y)").as_deref(), Some("http://x.y"));
        assert_eq!(first_link("no link"), None);
    }
}
