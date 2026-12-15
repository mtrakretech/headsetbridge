//! Phone notifications and calls on the PC: a chime or ring in the headset (on its own
//! "HeadsetBridge alerts" stream) and an optional desktop notification.

use crate::player::PwPlayer;
use hb_core::audio::{AudioConfig, LatencyMode};
#[cfg(target_os = "linux")]
use std::collections::HashMap;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const RATE: u32 = 48000;
/// A call rings at most this long if the phone never says it ended.
pub const RING_LIMIT: Duration = Duration::from_secs(45);
/// Close the alerts stream after this much quiet (it shows in the volume mixer).
const IDLE_CLOSE: Duration = Duration::from_secs(3);

fn tone(out: &mut Vec<i16>, freqs: &[f32], secs: f32, amp: f32, decay: f32) {
    let n = (secs * RATE as f32) as usize;
    let fade = (0.015 * RATE as f32) as usize;
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let mut v: f32 = freqs.iter().map(|f| (t * f * TAU).sin()).sum::<f32>() / freqs.len() as f32;
        // Short fades at both ends avoid clicks; `decay` gives a bell-like tail.
        let edge = (i.min(n - 1 - i) as f32 / fade as f32).min(1.0);
        v *= amp * edge * (-t * decay).exp();
        let s = (v * 32767.0) as i16;
        out.push(s);
        out.push(s);
    }
}

fn silence(out: &mut Vec<i16>, secs: f32) {
    out.extend(std::iter::repeat_n(0, (secs * RATE as f32) as usize * 2));
}

/// Two soft rising notes, ~0.36 s, interleaved stereo at 48 kHz.
pub fn chime() -> Vec<i16> {
    let mut v = Vec::new();
    tone(&mut v, &[987.8], 0.14, 0.32, 6.0);
    tone(&mut v, &[1318.5], 0.22, 0.32, 9.0);
    v
}

/// One ring cadence: ring 0.4 s, gap 0.2 s, ring 0.4 s, quiet 2.0 s (3 s total).
pub fn ring_cycle() -> Vec<i16> {
    let mut v = Vec::new();
    tone(&mut v, &[440.0, 480.0], 0.4, 0.3, 0.0);
    silence(&mut v, 0.2);
    tone(&mut v, &[440.0, 480.0], 0.4, 0.3, 0.0);
    silence(&mut v, 2.0);
    v
}

/// Which call (if any) is ringing, with the 45 s safety limit.
#[derive(Default)]
pub struct Ringer {
    current: Option<(String, Instant)>,
}

impl Ringer {
    pub fn start(&mut self, key: String, now: Instant) {
        self.current = Some((key, now));
    }

    pub fn stop(&mut self, key: &str) {
        if self.current.as_ref().is_some_and(|(k, _)| k == key) {
            self.current = None;
        }
    }

    pub fn stop_all(&mut self) {
        self.current = None;
    }

    pub fn active(&mut self, now: Instant) -> bool {
        if self.current.as_ref().is_some_and(|(_, t)| now.duration_since(*t) > RING_LIMIT) {
            self.current = None;
        }
        self.current.is_some()
    }
}

pub enum Alert {
    Chime,
    Ring(String),
    StopRing(String),
    StopAll,
    /// Loudness of chimes and rings, 0.0..=1.0.
    Loudness(f32),
    /// Desktop notification, replacing an earlier one with the same key.
    Show {
        key: String,
        title: String,
        body: String,
        urgent: bool,
    },
    Close(String),
}

/// Plays alerts on a background thread; sending never blocks.
#[derive(Clone)]
pub struct Alerts {
    tx: mpsc::Sender<Alert>,
}

impl Alerts {
    pub fn start() -> Alerts {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("alerts".into()).spawn(move || run(rx)).expect("spawn alerts thread");
        Alerts { tx }
    }

    pub fn send(&self, a: Alert) {
        let _ = self.tx.send(a);
    }
}

/// Samples at a loudness from 0 (silent) to 1 (as made); never louder.
pub fn scaled(samples: &[i16], loudness: f32) -> Vec<i16> {
    let g = loudness.clamp(0.0, 1.0);
    samples.iter().map(|&x| (x as f32 * g).round() as i16).collect()
}

fn run(rx: mpsc::Receiver<Alert>) {
    let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
    let mut queue: VecDeque<i16> = VecDeque::new();
    let mut ringer = Ringer::default();
    let mut player: Option<PwPlayer> = None;
    let mut idle_since: Option<Instant> = None;
    let notifier = Notifier::connect();
    let mut chunk = Vec::with_capacity(960);
    let mut loud = 0.7f32;
    loop {
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(Alert::Chime) => {
                // Don't stack chimes when a burst of notifications arrives.
                if queue.len() < RATE as usize {
                    queue.extend(scaled(&chime(), loud));
                }
            }
            Ok(Alert::Ring(key)) => {
                if !ringer.active(Instant::now()) {
                    queue.clear();
                }
                ringer.start(key, Instant::now());
            }
            Ok(Alert::StopRing(key)) => {
                let was = ringer.active(Instant::now());
                ringer.stop(&key);
                if was && !ringer.active(Instant::now()) {
                    queue.clear();
                }
            }
            Ok(Alert::StopAll) => {
                ringer.stop_all();
                queue.clear();
            }
            Ok(Alert::Loudness(v)) => loud = v,
            Ok(Alert::Show { key, title, body, urgent }) => notifier.show(&key, &title, &body, urgent),
            Ok(Alert::Close(key)) => notifier.close(&key),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if queue.is_empty() && ringer.active(Instant::now()) {
            queue.extend(scaled(&ring_cycle(), loud));
        }
        if queue.is_empty() {
            if player.is_some() && idle_since.get_or_insert_with(Instant::now).elapsed() > IDLE_CLOSE {
                player = None;
                idle_since = None;
            }
            continue;
        }
        idle_since = None;
        if player.is_none() {
            match PwPlayer::new("HeadsetBridge alerts", "headsetbridge.alerts", &cfg, "Notification") {
                Ok(p) => player = Some(p),
                Err(e) => {
                    eprintln!("alerts: {e}");
                    queue.clear();
                    continue;
                }
            }
        }
        let p = player.as_mut().unwrap();
        while p.fill_ms() < 60.0 && !queue.is_empty() {
            chunk.clear();
            chunk.extend(queue.drain(..queue.len().min(960)));
            p.write(&chunk);
        }
    }
}

/// Notification servers may render a markup subset in the body: phone text is shown as-is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn escape_markup(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Desktop notifications over `org.freedesktop.Notifications`. Fails soft without a bus.
#[cfg(target_os = "linux")]
struct Notifier {
    conn: Option<zbus::blocking::Connection>,
    ids: std::cell::RefCell<HashMap<String, u32>>,
}

#[cfg(target_os = "linux")]
impl Notifier {
    fn connect() -> Self {
        Self { conn: zbus::blocking::Connection::session().ok(), ids: Default::default() }
    }

    fn show(&self, key: &str, title: &str, body: &str, urgent: bool) {
        let Some(c) = &self.conn else { return };
        let replaces = self.ids.borrow().get(key).copied().unwrap_or(0);
        let mut hints: HashMap<&str, zbus::zvariant::Value> = HashMap::new();
        hints.insert("urgency", zbus::zvariant::Value::U8(if urgent { 2 } else { 1 }));
        // Must match the launcher (app.headsetbridge.desktop) so the desktop shows our name and icon.
        hints.insert("desktop-entry", zbus::zvariant::Value::from(crate::autostart::APP_ID));
        let actions: Vec<&str> = Vec::new();
        let timeout: i32 = if urgent { 0 } else { -1 };
        let reply = c.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &("HeadsetBridge", replaces, "phone", title, escape_markup(body), actions, hints, timeout),
        );
        match reply.and_then(|m| m.body().deserialize::<u32>()) {
            Ok(id) => {
                self.ids.borrow_mut().insert(key.to_string(), id);
            }
            Err(e) => eprintln!("desktop notification failed: {e}"),
        }
    }

    fn close(&self, key: &str) {
        let (Some(c), Some(id)) = (&self.conn, self.ids.borrow_mut().remove(key)) else { return };
        let _ = c.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "CloseNotification",
            &(id,),
        );
    }
}

/// Windows: toast notifications. Closing an earlier toast isn't supported; it just times out.
#[cfg(windows)]
struct Notifier;

#[cfg(windows)]
impl Notifier {
    fn connect() -> Self {
        Notifier
    }

    fn show(&self, _key: &str, title: &str, body: &str, _urgent: bool) {
        use tauri_winrt_notification::Toast;
        if let Err(e) = Toast::new(Toast::POWERSHELL_APP_ID).title(title).text1(body).show() {
            eprintln!("desktop notification failed: {e}");
        }
    }

    fn close(&self, _key: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_loudness_scales_and_clamps() {
        assert_eq!(scaled(&[1000, -1000, 0], 0.5), vec![500, -500, 0]);
        assert_eq!(scaled(&[1000], 0.0), vec![0]);
        assert_eq!(scaled(&[30000], 2.0), vec![30000], "never louder than the original");
    }

    fn secs(v: &[i16]) -> f32 {
        v.len() as f32 / 2.0 / RATE as f32
    }

    fn peak(v: &[i16]) -> i16 {
        v.iter().map(|s| s.saturating_abs()).max().unwrap_or(0)
    }

    #[test]
    fn chime_is_short_and_bounded() {
        let c = chime();
        assert!((0.2..0.6).contains(&secs(&c)), "chime lasts {} s", secs(&c));
        assert!(peak(&c) > 3000, "audible");
        assert!(peak(&c) < 15000, "not startling: {}", peak(&c));
        assert!(peak(&c[c.len() - 200..]) < 300, "fades out, no click");
    }

    #[test]
    fn ring_cycle_rings_then_pauses() {
        let r = ring_cycle();
        assert!((secs(&r) - 3.0).abs() < 0.01);
        let at = |t: f32| (t * RATE as f32) as usize * 2;
        assert!(peak(&r[at(0.05)..at(0.35)]) > 3000, "first ring");
        assert!(peak(&r[at(0.65)..at(0.95)]) > 3000, "second ring");
        assert_eq!(peak(&r[at(1.05)..]), 0, "quiet gap");
    }

    #[test]
    fn notification_text_is_escaped() {
        assert_eq!(escape_markup("a < b & <b>x</b>"), "a &lt; b &amp; &lt;b&gt;x&lt;/b&gt;");
        assert_eq!(escape_markup("plain"), "plain");
    }

    #[test]
    fn ring_stops_after_limit_or_stop() {
        let mut r = Ringer::default();
        let t0 = std::time::Instant::now();
        r.start("call1".into(), t0);
        assert!(r.active(t0 + std::time::Duration::from_secs(10)));
        assert!(!r.active(t0 + RING_LIMIT + std::time::Duration::from_millis(1)), "gives up after the limit");
        r.start("call1".into(), t0);
        r.stop("other");
        assert!(r.active(t0), "another key does not stop it");
        r.stop("call1");
        assert!(!r.active(t0));
    }
}
