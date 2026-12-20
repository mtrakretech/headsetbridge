//! The phone's player as a desktop media player (MPRIS), so the keyboard's media keys and
//! GNOME's media controls play, pause and skip on the phone. It appears only while a phone
//! reports something to play, and the PC's own auto-pause ignores it.

use crate::receiver::{Hub, HubCmd};
use hb_core::identity::Fingerprint;
use hb_core::proto::MediaCmd;
use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

pub const BUS_NAME: &str = "org.mpris.MediaPlayer2.headsetbridge";
const PATH: &str = "/org/mpris/MediaPlayer2";

/// What the phone's player shows, as the desktop sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub fp: Option<Fingerprint>,
    pub phone: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// The phone whose player the media keys control: the one playing, else the last one that
/// showed a track.
pub fn pick(hub: &Hub) -> Shown {
    let st = hub.state.lock().unwrap();
    let mut phones: Vec<_> = st.phones.iter().filter(|(_, v)| v.online).filter_map(|(fp, v)| v.now_playing.as_ref().map(|np| (fp, v, np))).collect();
    phones.sort_by_key(|(_, _, np)| !np.playing);
    phones
        .first()
        .map(|(fp, v, np)| Shown { fp: Some(**fp), phone: v.name.clone(), title: np.title.clone(), artist: np.artist.clone(), playing: np.playing })
        .unwrap_or_default()
}

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Phone (HeadsetBridge)".into()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        crate::autostart::APP_ID.into()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    hub: Hub,
    shown: Shown,
}

impl Player {
    fn press(&self, cmd: MediaCmd) {
        if let Some(fp) = self.shown.fp {
            let _ = self.hub.cmds.send(HubCmd::PhoneMedia(fp, cmd));
        }
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play_pause(&self) {
        self.press(MediaCmd::PlayPause);
    }
    fn play(&self) {
        if !self.shown.playing {
            self.press(MediaCmd::PlayPause);
        }
    }
    fn pause(&self) {
        if self.shown.playing {
            self.press(MediaCmd::PlayPause);
        }
    }
    fn stop(&self) {
        self.pause();
    }
    fn next(&self) {
        self.press(MediaCmd::Next);
    }
    fn previous(&self) {
        self.press(MediaCmd::Previous);
    }
    #[zbus(property)]
    fn playback_status(&self) -> String {
        if self.shown.playing { "Playing" } else { "Paused" }.into()
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let mut m = HashMap::new();
        let put = |m: &mut HashMap<String, OwnedValue>, k: &str, v: Value| {
            if let Ok(v) = OwnedValue::try_from(v) {
                m.insert(k.to_string(), v);
            }
        };
        put(&mut m, "mpris:trackid", Value::from(zbus::zvariant::ObjectPath::from_static_str_unchecked("/app/headsetbridge/track")));
        put(&mut m, "xesam:title", Value::from(if self.shown.title.is_empty() { self.shown.phone.clone() } else { self.shown.title.clone() }));
        put(&mut m, "xesam:artist", Value::from(vec![if self.shown.artist.is_empty() { self.shown.phone.clone() } else { self.shown.artist.clone() }]));
        put(&mut m, "xesam:album", Value::from(format!("on {}", self.shown.phone)));
        m
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn position(&self) -> i64 {
        0
    }
}

/// Runs for the app's lifetime on the tokio runtime: shows the player while a phone has
/// something to play, keeps its title and state current, and hides it otherwise.
pub fn spawn(hub: Hub, enabled: impl Fn() -> bool + Send + 'static) {
    tokio::spawn(async move {
        let Ok(conn) = zbus::connection::Builder::session().and_then(|b| b.serve_at(PATH, Root)) else { return };
        let Ok(conn) = conn.serve_at(PATH, Player { hub: hub.clone(), shown: Shown::default() }) else { return };
        let Ok(conn) = conn.build().await else { return };
        let mut owned = false;
        let mut last = Shown::default();
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            let now = if enabled() { pick(&hub) } else { Shown::default() };
            let want = now.fp.is_some();
            if want && !owned {
                owned = conn.request_name(BUS_NAME).await.is_ok();
            } else if !want && owned {
                let _ = conn.release_name(BUS_NAME).await;
                owned = false;
            }
            if now != last {
                if let Ok(iface) = conn.object_server().interface::<_, Player>(PATH).await {
                    iface.get_mut().await.shown = now.clone();
                    let em = iface.signal_emitter();
                    let p = iface.get().await;
                    let _ = p.playback_status_changed(em).await;
                    let _ = p.metadata_changed(em).await;
                }
                last = now;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn our_bus_name_is_an_mpris_name() {
        assert!(super::BUS_NAME.starts_with("org.mpris.MediaPlayer2."));
    }
}
