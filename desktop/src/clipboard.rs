//! Clipboard sync with phones (opt-in). Text copied on the PC goes to connected phones;
//! text a phone copied lands on the PC's clipboard. Images go both ways as PNG files named
//! `hb-clip-…` over the file channel.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The last text we saw or set, so a change we made ourselves isn't sent back.
#[derive(Clone, Default)]
pub struct Shared {
    last: Arc<Mutex<String>>,
    last_image: Arc<Mutex<u64>>,
}

/// File names starting with this are clipboard images, not downloads (same on the phone).
pub const IMAGE_PREFIX: &str = "hb-clip-";

/// Largest clipboard image sent (PNG bytes).
pub const MAX_IMAGE: usize = 40 * 1024 * 1024;

fn hash(b: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

/// RGBA pixels to PNG bytes.
pub fn encode_png(width: usize, height: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, width as u32, height as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().ok()?;
        w.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// PNG bytes to (width, height, RGBA pixels).
pub fn decode_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((w, h, rgba))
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

    /// Whether these image pixels are new (and remembers them).
    pub fn image_changed(&self, rgba: &[u8]) -> bool {
        let h = hash(rgba);
        let mut last = self.last_image.lock().unwrap();
        if *last == h {
            return false;
        }
        *last = h;
        true
    }

    /// Records text we are about to put on the clipboard (from a phone).
    pub fn set_from_phone(&self, text: &str) {
        *self.last.lock().unwrap() = text.to_string();
    }
}

/// Watches the PC clipboard while `enabled()` and calls `send` with new text; returns the
/// writer used to apply text from phones.
pub fn spawn(
    shared: Shared,
    enabled: impl Fn() -> bool + Send + 'static,
    send: impl Fn(String) + Send + 'static,
    send_image: impl Fn(Vec<u8>) + Send + 'static,
) -> Writer {
    let (tx, rx) = std::sync::mpsc::channel::<Put>();
    let sh = shared.clone();
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            // The clipboard object must stay alive: on Linux it serves what we copied.
            let mut cb: Option<arboard::Clipboard> = None;
            let mut primed = false;
            loop {
                match rx.recv_timeout(Duration::from_millis(1000)) {
                    Ok(put) => {
                        if cb.is_none() {
                            cb = arboard::Clipboard::new().ok();
                        }
                        match put {
                            Put::Text(text) => {
                                sh.set_from_phone(&text);
                                if let Some(c) = cb.as_mut() {
                                    let _ = c.set_text(text);
                                }
                            }
                            Put::Png(bytes) => {
                                if let Some((width, height, rgba)) = decode_png(&bytes) {
                                    sh.image_changed(&rgba);
                                    if let Some(c) = cb.as_mut() {
                                        let _ = c.set_image(arboard::ImageData { width, height, bytes: rgba.into() });
                                    }
                                }
                            }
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
                // A copied picture: only when the clipboard holds no text.
                let text = cb.as_mut().and_then(|c| c.get_text().ok());
                if text.is_none() {
                    if let Some(img) = cb.as_mut().and_then(|c| c.get_image().ok())
                        && sh.image_changed(&img.bytes)
                        && primed
                        && let Some(png) = encode_png(img.width, img.height, &img.bytes)
                        && png.len() <= MAX_IMAGE
                    {
                        send_image(png);
                    }
                    primed = true;
                    continue;
                }
                let Some(text) = text else { continue };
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

enum Put {
    Text(String),
    Png(Vec<u8>),
}

/// Puts text or a picture from a phone on the PC clipboard.
#[derive(Clone)]
pub struct Writer(std::sync::mpsc::Sender<Put>);

impl Writer {
    pub fn set(&self, text: String) {
        let _ = self.0.send(Put::Text(text));
    }

    pub fn set_png(&self, png: Vec<u8>) {
        let _ = self.0.send(Put::Png(png));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_and_image_dedup() {
        let px: Vec<u8> = (0..4 * 3 * 2).map(|i| i as u8).collect();
        let png = encode_png(3, 2, &px).unwrap();
        assert_eq!(decode_png(&png).unwrap(), (3, 2, px.clone()));
        let s = Shared::default();
        assert!(s.image_changed(&px));
        assert!(!s.image_changed(&px));
    }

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
