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
    /// Position in the track, µs (0 when the player doesn't say).
    pub position_us: i64,
    /// Track length, µs (0 = unknown).
    pub length_us: i64,
}

/// A request for the PC's player, from the UI or a phone.
pub enum MediaReq {
    Cmd(hb_core::proto::MediaCmd),
    SeekTo(u64),
}

/// MPRIS `Seek` takes an offset: how far to move from `now_us` to reach `target_ms`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn seek_offset_us(target_ms: u64, now_us: i64) -> i64 {
    target_ms as i64 * 1000 - now_us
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
#[cfg(target_os = "linux")]
pub struct Mpris {
    conn: Option<zbus::blocking::Connection>,
}

const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
#[cfg(target_os = "linux")]
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

#[cfg(target_os = "linux")]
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
            .filter(|n| n.starts_with(MPRIS_PREFIX) && !n.starts_with(crate::mpris::BUS_NAME))
            .filter_map(|bus| {
                let status = c
                    .call_method(
                        Some(bus.as_str()),
                        "/org/mpris/MediaPlayer2",
                        Some("org.freedesktop.DBus.Properties"),
                        "Get",
                        &(PLAYER_IFACE, "PlaybackStatus"),
                    )
                    .ok()?
                    .body()
                    .deserialize::<zbus::zvariant::OwnedValue>()
                    .ok()?;
                let status: String = status.try_into().ok()?;
                let (title, artist, length_us) = metadata(c, &bus);
                let position_us = c
                    .call_method(Some(bus.as_str()), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &(PLAYER_IFACE, "Position"))
                    .ok()
                    .and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedValue>().ok())
                    .and_then(|v| i64::try_from(v).ok())
                    .unwrap_or(0);
                Some(Player { playing: status == "Playing", bus, title, artist, position_us, length_us })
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

    /// Moves the active player to `target_ms` into its track.
    pub fn seek_to(&self, target_ms: u64) {
        let Some(c) = &self.conn else { return };
        let players = self.players();
        let Some(p) = pick_active(&players) else { return };
        let off = seek_offset_us(target_ms, p.position_us);
        if let Err(e) = c.call_method(Some(p.bus.as_str()), "/org/mpris/MediaPlayer2", Some(PLAYER_IFACE), "Seek", &(off,)) {
            eprintln!("media: Seek: {e}");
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

/// Title, artist and length (µs) from a player's `Metadata`; empty when the player gives none.
#[cfg(target_os = "linux")]
fn metadata(c: &zbus::blocking::Connection, bus: &str) -> (String, String, i64) {
    use zbus::zvariant::OwnedValue;
    let Ok(reply) = c.call_method(Some(bus), "/org/mpris/MediaPlayer2", Some("org.freedesktop.DBus.Properties"), "Get", &(PLAYER_IFACE, "Metadata")) else {
        return Default::default();
    };
    let Ok(v) = reply.body().deserialize::<OwnedValue>() else { return Default::default() };
    let Ok(map) = std::collections::HashMap::<String, OwnedValue>::try_from(v) else { return Default::default() };
    let title = map.get("xesam:title").and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
    let artist = map.get("xesam:artist").and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok()).map(|a| a.join(", ")).unwrap_or_default();
    let length = map
        .get("mpris:length")
        .and_then(|v| {
            let v = v.try_clone().ok()?;
            i64::try_from(v.try_clone().ok()?).ok().or_else(|| u64::try_from(v).ok().map(|x| x as i64))
        })
        .unwrap_or(0);
    (title, artist, length)
}

/// Windows: the system media controls (SMTC), the same players the volume flyout shows
/// (Spotify, browsers, Media Player…). Each session is keyed by its app id.
#[cfg(windows)]
pub struct Mpris {
    mgr: Option<windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager>,
}

#[cfg(windows)]
impl Mpris {
    pub fn connect() -> Self {
        use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as M;
        let mgr = M::RequestAsync().and_then(|op| op.join()).map_err(|e| eprintln!("media: SMTC: {e}")).ok();
        Self { mgr }
    }

    pub fn available(&self) -> bool {
        self.mgr.is_some()
    }

    fn sessions(&self) -> Vec<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
        let Some(m) = &self.mgr else { return Vec::new() };
        m.GetSessions().map(|list| list.into_iter().collect()).unwrap_or_default()
    }

    fn find(&self, id: &str) -> Option<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
        self.sessions().into_iter().find(|s| s.SourceAppUserModelId().map(|h| h.to_string()).as_deref() == Ok(id))
    }

    pub fn players(&self) -> Vec<Player> {
        use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as St;
        self.sessions()
            .into_iter()
            .filter_map(|s| {
                let bus = s.SourceAppUserModelId().ok()?.to_string();
                let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|st| st == St::Playing).unwrap_or(false);
                let (title, artist) = s
                    .TryGetMediaPropertiesAsync()
                    .and_then(|op| op.join())
                    .map(|p| (p.Title().map(|h| h.to_string()).unwrap_or_default(), p.Artist().map(|h| h.to_string()).unwrap_or_default()))
                    .unwrap_or_default();
                // TimeSpan ticks are 100 ns.
                let (position_us, length_us) = s
                    .GetTimelineProperties()
                    .map(|t| {
                        let pos = t.Position().map(|d| d.Duration / 10).unwrap_or(0);
                        let end = t.EndTime().map(|d| d.Duration / 10).unwrap_or(0);
                        (pos, end)
                    })
                    .unwrap_or((0, 0));
                Some(Player { bus, playing, title, artist, position_us, length_us })
            })
            .collect()
    }

    pub fn command(&self, cmd: hb_core::proto::MediaCmd) {
        use hb_core::proto::MediaCmd;
        let Some(m) = &self.mgr else { return };
        let Ok(s) = m.GetCurrentSession() else { return };
        let r = match cmd {
            MediaCmd::PlayPause => s.TryTogglePlayPauseAsync(),
            MediaCmd::Next => s.TrySkipNextAsync(),
            MediaCmd::Previous => s.TrySkipPreviousAsync(),
        };
        if let Err(e) = r.and_then(|op| op.join()) {
            eprintln!("media: {cmd:?}: {e}");
        }
    }

    pub fn seek_to(&self, target_ms: u64) {
        let Some(m) = &self.mgr else { return };
        let Ok(s) = m.GetCurrentSession() else { return };
        let _ = s.TryChangePlaybackPositionAsync(target_ms as i64 * 10_000).and_then(|op| op.join());
    }

    pub fn apply(&self, action: &Action) {
        let (id, play) = match action {
            Action::Pause(b) => (b, false),
            Action::Play(b) => (b, true),
        };
        let Some(s) = self.find(id) else { return };
        let r = if play { s.TryPlayAsync() } else { s.TryPauseAsync() };
        if let Err(e) = r.and_then(|op| op.join()) {
            eprintln!("media: {} {id}: {e}", if play { "Play" } else { "Pause" });
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub struct Mpris;

#[cfg(not(any(target_os = "linux", windows)))]
impl Mpris {
    pub fn connect() -> Self {
        Mpris
    }
    pub fn available(&self) -> bool {
        false
    }
    pub fn players(&self) -> Vec<Player> {
        Vec::new()
    }
    pub fn command(&self, _cmd: hb_core::proto::MediaCmd) {}
    pub fn seek_to(&self, _target_ms: u64) {}
    pub fn apply(&self, _action: &Action) {}
}

/// Background thread: every 300 ms, read players, apply auto-pause, report PC playback.
pub fn spawn_watcher(
    state: std::sync::Arc<std::sync::Mutex<crate::receiver::HubState>>,
    cmds: tokio::sync::mpsc::UnboundedSender<crate::receiver::HubCmd>,
    repaint: std::sync::Arc<dyn Fn() + Send + Sync>,
) -> std::sync::mpsc::Sender<MediaReq> {
    let (media_tx, media_rx) = std::sync::mpsc::channel::<MediaReq>();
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
            let mut last_progress: Option<(Instant, u64, u64, bool)> = None;
            let mut last_vol: Option<(f32, bool)> = None;
            let mut vol_checked = Instant::now() - Duration::from_secs(5);
            loop {
                // A media button wakes us at once; otherwise poll every 300 ms.
                match media_rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(MediaReq::Cmd(cmd)) => mpris.command(cmd),
                    Ok(MediaReq::SeekTo(ms)) => {
                        mpris.seek_to(ms);
                        last_progress = None; // report the new position at once
                    }
                    Err(_) => {}
                }
                if vol_checked.elapsed() >= Duration::from_secs(1) {
                    vol_checked = Instant::now();
                    let v = crate::pc_capture::pc_volume();
                    if let (Some((level, muted)), true) = (v, v != last_vol) {
                        last_vol = v;
                        if cmds.send(crate::receiver::HubCmd::PcVolume(level, muted)).is_err() {
                            return;
                        }
                    }
                }
                let (enabled, phone_playing) = {
                    let st = state.lock().unwrap();
                    (st.settings.pause_pc_media, st.phones.values().any(|p| p.pause_pc && p.playing() && !p.muted && !p.receiving_pc))
                };
                let players = mpris.players();
                for a in policy.tick(enabled, phone_playing, &players, Instant::now()) {
                    mpris.apply(&a);
                }
                if let Some(p) = pick_active(&players) {
                    let (pos, len) = ((p.position_us.max(0) / 1000) as u64, (p.length_us.max(0) / 1000) as u64);
                    // Every second while playing; once on pause, seek or track change.
                    let due = match last_progress {
                        None => true,
                        Some((t, _, l, was)) => was != p.playing || l != len || (p.playing && t.elapsed() >= Duration::from_secs(1)),
                    };
                    if due {
                        last_progress = Some((Instant::now(), pos, len, p.playing));
                        if cmds.send(crate::receiver::HubCmd::PcProgress(pos, len)).is_err() {
                            return;
                        }
                    }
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
    fn seek_offset_is_target_minus_now() {
        assert_eq!(seek_offset_us(90_000, 30_000_000), 60_000_000);
        assert_eq!(seek_offset_us(10_000, 30_000_000), -20_000_000);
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
