//! File transfers with phones, as the UI lists them, and sending files to a phone.

use crate::receiver::HubState;
use hb_core::files;
use hb_core::identity::Fingerprint;
use hb_core::session::ControlHandle;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where files from phones are saved: `Downloads/HeadsetBridge`.
pub fn inbox_dir() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|u| u.download_dir().map(PathBuf::from))
        .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join("Downloads")))
        .unwrap_or_else(std::env::temp_dir)
        .join("HeadsetBridge")
}

/// Where clipboard pictures land briefly before they go on the clipboard.
pub fn clip_dir() -> PathBuf {
    let d = std::env::temp_dir().join("headsetbridge-clip");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Active,
    Saved(PathBuf),
    Sent,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub id: u64,
    pub phone: String,
    pub name: String,
    pub size: u64,
    pub done: u64,
    /// From the phone to this PC.
    pub incoming: bool,
    pub status: Status,
}

/// Most transfers kept in the list.
const KEEP: usize = 30;

/// Adds or updates a transfer in the UI list.
pub fn upsert(state: &Mutex<HubState>, t: Transfer) {
    let mut st = state.lock().unwrap();
    if let Some(x) = st.transfers.iter_mut().find(|x| x.id == t.id) {
        *x = t;
    } else {
        st.transfers.insert(0, t);
        st.transfers.truncate(KEEP);
    }
}

pub fn update(state: &Mutex<HubState>, id: u64, f: impl FnOnce(&mut Transfer)) {
    if let Some(x) = state.lock().unwrap().transfers.iter_mut().find(|x| x.id == id) {
        f(x);
    }
}

/// Sends files to a phone one after another, paced so the link's queue stays short.
pub fn spawn_send(ctl: ControlHandle, state: Arc<Mutex<HubState>>, fp: Fingerprint, phone: String, paths: Vec<PathBuf>, repaint: Arc<dyn Fn() + Send + Sync>) {
    std::thread::Builder::new()
        .name("send-files".into())
        .spawn(move || {
            for path in paths {
                if !path.is_file() {
                    continue;
                }
                let id = files::new_id();
                let size = path.metadata().map(|m| m.len()).unwrap_or(0);
                let name = files::safe_name(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                upsert(&state, Transfer { id, phone: phone.clone(), name, size, done: 0, incoming: false, status: Status::Active });
                repaint();
                let mut done = 0u64;
                let mut last_ui = std::time::Instant::now();
                let res = files::send_file(&path, id, |m| {
                    if let hb_core::proto::ControlMsg::FileChunk { data, .. } = &m {
                        done += data.len() as u64;
                        // About 8 MB/s: well within Wi-Fi, and the queue never piles up.
                        std::thread::sleep(Duration::from_millis(6));
                    }
                    let cancelled = state.lock().unwrap().transfers.iter().any(|t| t.id == id && t.status != Status::Active);
                    if cancelled {
                        return false;
                    }
                    if last_ui.elapsed() > Duration::from_millis(250) {
                        update(&state, id, |t| t.done = done);
                        repaint();
                        last_ui = std::time::Instant::now();
                    }
                    ctl.send_to(fp, m)
                });
                update(&state, id, |t| {
                    t.done = done;
                    if t.status == Status::Active {
                        t.status = match &res {
                            Ok(n) if *n == size => Status::Sent,
                            Ok(_) => Status::Failed("phone disconnected".into()),
                            Err(e) => Status::Failed(e.to_string()),
                        };
                    }
                });
                repaint();
            }
        })
        .expect("spawn send-files thread");
}

/// "1.4 MB"
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_read_well() {
        assert_eq!(super::human(999), "999 B");
        assert_eq!(super::human(48_000), "48 KB");
        assert_eq!(super::human(1_400_000), "1.4 MB");
        assert_eq!(super::human(2_500_000_000), "2.50 GB");
    }
}
