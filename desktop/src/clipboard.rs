//! Clipboard sync with phones (opt-in). Text copied on the PC goes to connected phones;
//! text a phone copied lands on the PC's clipboard. Images and files are not synced.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The last text we saw or set, so a change we made ourselves isn't sent back.
#[derive(Clone, Default)]
pub struct Shared {
    last: Arc<Mutex<String>>,
}

/// Longest text synced; more is cut (messages are capped at 64 KiB).
pub const MAX: usize = 60_000;

impl Shared {
    /// What to send for clipboard text `now`, if it is new.
    pub fn changed(&self, now: &str) -> Option<String> {
        let mut last = self.last.lock().unwrap();
        if now.is_empty() || *last == now {
            return None;
        }
        *last = now.to_string();
        Some(now.chars().take(MAX).collect())
    }

    /// Records text we are about to put on the clipboard (from a phone).
    pub fn set_from_phone(&self, text: &str) {
        *self.last.lock().unwrap() = text.to_string();
    }
}

/// Watches the PC clipboard while `enabled()` and calls `send` with new text; returns the
/// writer used to apply text from phones.
pub fn spawn(shared: Shared, enabled: impl Fn() -> bool + Send + 'static, send: impl Fn(String) + Send + 'static) -> Writer {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let sh = shared.clone();
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            // The clipboard object must stay alive: on Linux it serves what we copied.
            let mut cb: Option<arboard::Clipboard> = None;
            let mut primed = false;
            loop {
                match rx.recv_timeout(Duration::from_millis(1000)) {
                    Ok(text) => {
                        if cb.is_none() {
                            cb = arboard::Clipboard::new().ok();
                        }
                        sh.set_from_phone(&text);
                        if let Some(c) = cb.as_mut() {
                            let _ = c.set_text(text);
                        }
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                }
                if !enabled() {
                    primed = false;
                    continue;
                }
                if cb.is_none() {
                    cb = arboard::Clipboard::new().ok();
                }
                let Some(text) = cb.as_mut().and_then(|c| c.get_text().ok()) else { continue };
                // What was already copied when sync was turned on is not sent.
                if !primed {
                    let _ = sh.changed(&text);
                    primed = true;
                    continue;
                }
                if let Some(t) = sh.changed(&text) {
                    send(t);
                }
            }
        })
        .expect("spawn clipboard thread");
    Writer(tx)
}

/// Puts text from a phone on the PC clipboard.
#[derive(Clone)]
pub struct Writer(std::sync::mpsc::Sender<String>);

impl Writer {
    pub fn set(&self, text: String) {
        let _ = self.0.send(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_text_is_sent_once_and_phone_text_is_not_echoed() {
        let s = Shared::default();
        assert_eq!(s.changed("hello").as_deref(), Some("hello"));
        assert_eq!(s.changed("hello"), None, "unchanged");
        s.set_from_phone("from phone");
        assert_eq!(s.changed("from phone"), None, "not sent back to the phone");
        assert_eq!(s.changed(""), None, "empty ignored");
        assert_eq!(s.changed(&"x".repeat(MAX + 10)).unwrap().len(), MAX);
    }
}
