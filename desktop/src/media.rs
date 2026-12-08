//! Two-way auto-pause: pause the PC's media players (MPRIS) while a phone plays, resume
//! them when it stops, and tell phones when the PC's own media is playing.

use std::collections::HashSet;
use std::time::{Duration, Instant};

/// A phone must stay quiet this long before we resume what we paused.
pub const RESUME_AFTER: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Player {
    /// D-Bus name, e.g. `org.mpris.MediaPlayer2.firefox.instance_1_42`.
    pub bus: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
}

/// What a player shows, for the other side's "now playing" card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// "org.mpris.MediaPlayer2.firefox.instance_1_42" → "Firefox".
pub fn app_from_bus(bus: &str) -> String {
    let rest = bus.strip_prefix(MPRIS_PREFIX).unwrap_or(bus);
    let name = rest.split('.').next().unwrap_or(rest);
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The player a media button should go to: the first one playing, else the first one.
pub fn pick_active(players: &[Player]) -> Option<&Player> {
    players.iter().find(|p| p.playing).or_else(|| players.first())
}

impl Player {
    pub fn now_playing(&self) -> NowPlaying {
        NowPlaying { app: app_from_bus(&self.bus), title: self.title.clone(), artist: self.artist.clone(), playing: self.playing }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Pause(String),
    Play(String),
}

/// Pure decision logic, driven by a periodic tick.
#[derive(Default)]
pub struct AutoPause {
    /// Players we paused during the current phone-audio episode.
    paused_by_us: HashSet<String>,
    /// Players already handled in this episode: never paused twice, so a user who resumes
    /// one on purpose keeps it playing.
    handled: HashSet<String>,
    quiet_since: Option<Instant>,
}

impl AutoPause {
    pub fn tick(&mut self, enabled: bool, phone_playing: bool, players: &[Player], now: Instant) -> Vec<Action> {
        let mut out = Vec::new();
        if phone_playing && enabled {
            self.quiet_since = None;
            for p in players.iter().filter(|p| p.playing) {
                if self.handled.insert(p.bus.clone()) {
                    self.paused_by_us.insert(p.bus.clone());
                    out.push(Action::Pause(p.bus.clone()));
                }
            }
            return out;
        }
        if self.handled.is_empty() {
            return out;
        }
        let since = *self.quiet_since.get_or_insert(now);
        if now.duration_since(since) >= RESUME_AFTER || !enabled {
            for p in players {
                if self.paused_by_us.contains(&p.bus) && !p.playing {
                    out.push(Action::Play(p.bus.clone()));
                }
            }
            self.paused_by_us.clear();
            self.handled.clear();
            self.quiet_since = None;
        }
        out
    }

    /// The PC's own media is playing: some player plays that we did not pause.
    pub fn pc_playing(&self, players: &[Player]) -> bool {
        players.iter().any(|p| p.playing && !self.paused_by_us.contains(&p.bus))
    }
}

/// Talks to MPRIS players on the session bus. Every call fails soft: no bus, no players.
pub struct Mpris {
    conn: Option<zbus::blocking::Connection>,
}

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

impl Mpris {
    pub fn connect() -> Self {
        Self { conn: zbus::blocking::Connection::session().ok() }
    }

    pub fn available(&self) -> bool {
        self.conn.is_some()
    }

    pub fn players(&self) -> Vec<Player> {
        let Some(c) = &self.conn else { return Vec::new() };
        let names: Vec<String> = c
            .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())
            .and_then(|m| m.body().deserialize::<Vec<String>>())
            .unwrap_or_default();
        names
            .into_iter()
            .filter(|n| n.starts_with(MPRIS_PREFIX))
            .filter_map(|bus| {
                let status = c
                    .call_method(Some(bus.as_str()), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &(PLAYER_IFACE, "PlaybackStatus"))
                    .ok()?
                    .body()
                    .deserialize::<zbus::zvariant::OwnedValue>()
                    .ok()?;
                let status: String = status.try_into().ok()?;
                let (title, artist) = metadata(c, &bus);
                Some(Player { playing: status == "Playing", bus, title, artist })
            })
            .collect()
    }

    /// Presses a media button on the active player.
    pub fn command(&self, cmd: hb_core::proto::MediaCmd) {
        use hb_core::proto::MediaCmd;
        let Some(c) = &self.conn else { return };
        let players = self.players();
        let Some(p) = pick_active(&players) else { return };
        let method = match cmd {
            MediaCmd::PlayPause => "PlayPause",
            MediaCmd::Next => "Next",
            MediaCmd::Previous => "Previous",
        };
        if let Err(e) = c.call_method(Some(p.bus.as_str()), "/org/mpris/MediaPlayer2", Some(PLAYER_IFACE), method, &()) {
            eprintln!("media: {method}: {e}");
        }
    }

    pub fn apply(&self, action: &Action) {
        let Some(c) = &self.conn else { return };
        let (bus, method) = match action {
            Action::Pause(b) => (b, "Pause"),
            Action::Play(b) => (b, "Play"),
        };
        if let Err(e) = c.call_method(Some(bus.as_str()), "/org/mpris/MediaPlayer2", Some(PLAYER_IFACE), method, &()) {
            eprintln!("media: {method} {bus}: {e}");
        }
    }
}

/// Title and artist from a player's `Metadata`; empty when the player gives none.
fn metadata(c: &zbus::blocking::Connection, bus: &str) -> (String, String) {
    use zbus::zvariant::OwnedValue;
    let Ok(reply) = c.call_method(Some(bus), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &(PLAYER_IFACE, "Metadata")) else {
        return Default::default();
    };
    let Ok(v) = reply.body().deserialize::<OwnedValue>() else { return Default::default() };
    let Ok(map) = std::collections::HashMap::<String, OwnedValue>::try_from(v) else { return Default::default() };
    let title = map.get("xesam:title").and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
    let artist = map
        .get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .map(|a| a.join(", "))
        .unwrap_or_default();
    (title, artist)
}

/// Background thread: every 300 ms, read players, apply auto-pause, report PC playback.
pub fn spawn_watcher(
    state: std::sync::Arc<std::sync::Mutex<crate::receiver::HubState>>,
    cmds: tokio::sync::mpsc::UnboundedSender<crate::receiver::HubCmd>,
    repaint: std::sync::Arc<dyn Fn() + Send + Sync>,
) -> std::sync::mpsc::Sender<hb_core::proto::MediaCmd> {
    let (media_tx, media_rx) = std::sync::mpsc::channel::<hb_core::proto::MediaCmd>();
    std::thread::Builder::new()
        .name("media-watch".into())
        .spawn(move || {
            let mpris = Mpris::connect();
            state.lock().unwrap().media_control = mpris.available();
            if !mpris.available() {
                return;
            }
            let mut policy = AutoPause::default();
            let mut last_pc = false;
            let mut last_np: Option<NowPlaying> = None;
            loop {
                // A media button wakes us at once; otherwise poll every 300 ms.
                if let Ok(cmd) = media_rx.recv_timeout(Duration::from_millis(300)) {
                    mpris.command(cmd);
                }
                let (enabled, phone_playing) = {
                    let st = state.lock().unwrap();
                    (st.settings.pause_pc_media, st.phones.values().any(|p| p.playing() && !p.muted && !p.receiving_pc))
                };
                let players = mpris.players();
                for a in policy.tick(enabled, phone_playing, &players, Instant::now()) {
                    mpris.apply(&a);
                }
                let np = pick_active(&players).map(|p| p.now_playing());
                if np != last_np {
                    last_np = np.clone();
                    if cmds.send(crate::receiver::HubCmd::PcNowPlaying(np)).is_err() {
                        return;
                    }
                }
                let pc = policy.pc_playing(&players);
                if pc != last_pc {
                    last_pc = pc;
                    if cmds.send(crate::receiver::HubCmd::PcAudio(pc)).is_err() {
                        return;
                    }
                    repaint();
                }
            }
        })
        .expect("spawn media thread");
    media_tx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(bus: &str, playing: bool) -> Player {
        Player { bus: bus.into(), playing, ..Default::default() }
    }

    #[test]
    fn app_name_from_bus() {
        assert_eq!(app_from_bus("org.mpris.MediaPlayer2.firefox.instance_1_42"), "Firefox");
        assert_eq!(app_from_bus("org.mpris.MediaPlayer2.spotify"), "Spotify");
        assert_eq!(app_from_bus("org.mpris.MediaPlayer2.vlc"), "Vlc");
    }

    #[test]
    fn active_player_prefers_playing() {
        let players = [p("a", false), p("b", true), p("c", true)];
        assert_eq!(pick_active(&players).unwrap().bus, "b");
        assert_eq!(pick_active(&[p("a", false)]).unwrap().bus, "a");
        assert!(pick_active(&[]).is_none());
    }

    #[test]
    fn pauses_then_resumes_only_its_own() {
        let mut ap = AutoPause::default();
        let t0 = Instant::now();
        let acts = ap.tick(true, true, &[p("a", true), p("b", false)], t0);
        assert_eq!(acts, vec![Action::Pause("a".into())]);
        // Phone stops; not yet 3 s.
        assert!(ap.tick(true, false, &[p("a", false), p("b", false)], t0 + Duration::from_secs(1)).is_empty());
        let acts = ap.tick(true, false, &[p("a", false), p("b", false)], t0 + Duration::from_secs(5));
        assert_eq!(acts, vec![Action::Play("a".into())], "b was paused by the user, not by us");
    }

    #[test]
    fn no_loop_when_user_resumes() {
        let mut ap = AutoPause::default();
        let t0 = Instant::now();
        assert_eq!(ap.tick(true, true, &[p("a", true)], t0).len(), 1);
        // The user presses play on the PC while the phone still plays: leave it alone.
        assert!(ap.tick(true, true, &[p("a", true)], t0 + Duration::from_millis(300)).is_empty());
        assert!(ap.tick(true, true, &[p("a", true)], t0 + Duration::from_secs(2)).is_empty());
    }

    #[test]
    fn disabled_never_pauses() {
        let mut ap = AutoPause::default();
        assert!(ap.tick(false, true, &[p("a", true)], Instant::now()).is_empty());
    }

    #[test]
    fn pc_playing_ignores_players_we_paused() {
        let mut ap = AutoPause::default();
        let t0 = Instant::now();
        ap.tick(true, true, &[p("a", true)], t0);
        assert!(!ap.pc_playing(&[p("a", false)]));
        assert!(ap.pc_playing(&[p("a", false), p("c", true)]));
    }
}
