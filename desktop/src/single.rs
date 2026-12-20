//! One HeadsetBridge per user. A second launch (app menu, autostart, a double click) asks the
//! running copy to show its window and exits, instead of failing on the busy UDP port and
//! adding a second tray icon.

use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `$XDG_RUNTIME_DIR/headsetbridge.sock`, or the config dir without a runtime dir.
pub fn socket_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(crate::settings::config_dir).join("headsetbridge.sock")
}

pub enum Claim {
    /// We are the only copy; keep this listener alive to hear later launches.
    First(UnixListener),
    /// Another copy is running and was asked to show its window.
    AlreadyRunning,
}

/// Becomes the running copy, or wakes the one that is. With `wait`, keeps trying that long
/// for the other copy to exit (a restart after an update).
pub fn claim(path: &Path, wait: Duration, knock: &crate::knock::Knock) -> std::io::Result<Claim> {
    let deadline = Instant::now() + wait;
    loop {
        match UnixListener::bind(path) {
            Ok(l) => return Ok(Claim::First(l)),
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d)?;
                }
                continue;
            }
            Err(e) => return Err(e),
        }
        match UnixStream::connect(path) {
            Ok(mut s) => {
                if Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
                let _ = s.write_all(&knock.encode());
                return Ok(Claim::AlreadyRunning);
            }
            // Nobody listens: a copy that crashed left its socket behind.
            Err(_) => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Calls `show` whenever another launch knocks.
pub fn listen(l: UnixListener, on: impl Fn(crate::knock::Knock) + Send + 'static) {
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                if let Some(k) = crate::knock::read(&mut s) {
                    on(k);
                }
            }
        })
        .expect("spawn single-instance thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn second_launch_wakes_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hb.sock");
        let Claim::First(l) = claim(&path, Duration::ZERO, &crate::knock::Knock::Show).unwrap() else { panic!("first claim") };
        let shown = Arc::new(AtomicUsize::new(0));
        let s = shown.clone();
        listen(l, move |_| {
            s.fetch_add(1, Ordering::SeqCst);
        });
        assert!(matches!(claim(&path, Duration::ZERO, &crate::knock::Knock::Show).unwrap(), Claim::AlreadyRunning));
        let t = Instant::now();
        while shown.load(Ordering::SeqCst) == 0 && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shown.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stale_socket_is_taken_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hb.sock");
        drop(UnixListener::bind(&path).unwrap()); // the file stays, nobody listens
        assert!(matches!(claim(&path, Duration::ZERO, &crate::knock::Knock::Show).unwrap(), Claim::First(_)));
    }

    #[test]
    fn waits_for_the_old_copy_to_exit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hb.sock");
        let Claim::First(old) = claim(&path, Duration::ZERO, &crate::knock::Knock::Show).unwrap() else { panic!() };
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(old);
        });
        assert!(matches!(claim(&path, Duration::from_secs(3), &crate::knock::Knock::Show).unwrap(), Claim::First(_)));
    }
}
