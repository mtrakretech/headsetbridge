//! Runs the ReceiverServer and one audio pipeline thread per streaming phone.

use crate::alerts::{Alert, Alerts};
use crate::drift::DriftCorrector;
use crate::media::NowPlaying;
use crate::notes::{History, Note, Notes, Past};
use crate::pc_capture::{PcCapture, SinkMute};
use crate::player::PwPlayer;
use crate::settings::Settings;
use bytes::Bytes;
use hb_core::audio::{AudioConfig, JitterBuffer, LatencyMode, OpusDecoder, Pop};
use hb_core::identity::{DeviceIdentity, Fingerprint};
use hb_core::proto::{AudioPacket, ControlMsg, MediaCmd};
use hb_core::session::{ReceiverEvent, ReceiverServer};
use hb_core::trust::TrustStore;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How much decoded audio we keep queued for PipeWire.
/// 20 ms: a 10 ms ring underran whenever the OS delayed this thread by one tick.
const RING_TARGET_MS: f32 = 20.0;
/// A phone counts as playing if a packet arrived this recently (its silence gate stops sending).
const PLAYING_WINDOW: Duration = Duration::from_millis(700);
const TICK: Duration = Duration::from_millis(2);
const CLICK_THRESHOLD: i16 = 16384;
/// How often changed settings are written to disk.
const SAVE_EVERY: Duration = Duration::from_millis(500);

pub fn jitter_bounds(mode: LatencyMode) -> (u32, u32) {
    match mode {
        // Upper bounds cover Wi-Fi power-save bursts (100-300 ms). The buffer only grows
        // that far when the network really stalls; on a clean link it stays at the minimum.
        LatencyMode::Low => (10, 80),
        LatencyMode::Balanced => (20, 250),
        LatencyMode::Stable => (60, 400),
    }
}

#[derive(Clone, Debug)]
pub struct PairingPrompt {
    pub fp: Fingerprint,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug)]
pub struct PhoneView {
    pub name: String,
    pub streaming: bool,
    pub volume: f32,
    pub muted: bool,
    pub buffer_ms: u32,
    pub last_latency_ms: Option<f32>,
    /// Peak of recently played audio, 0.0–1.0 (after volume).
    pub level: f32,
    pub last_packet: Option<Instant>,
    /// Connected to this PC (streaming or not).
    pub online: bool,
    /// Battery percent and charging, as last reported.
    pub battery: Option<(u8, bool)>,
    /// What the phone's media player shows.
    pub now_playing: Option<NowPlaying>,
    /// This phone is receiving the PC's sound (its own stream is muted here meanwhile).
    pub receiving_pc: bool,
    /// The phone's own "pause the PC while I play" setting (on unless the phone says off).
    pub pause_pc: bool,
    /// The phone app's feature level: 1+ can be replied to, cleared and found from the PC.
    pub features: u32,
    /// "Find my phone" is ringing.
    pub finding: bool,
    /// The low-battery warning was shown for the current drop.
    pub battery_warned: bool,
    /// Recording this phone's sound now.
    pub recording: bool,
    /// The last finished recording.
    pub last_recording: Option<std::path::PathBuf>,
}

impl PhoneView {
    fn new(name: String, volume: f32, muted: bool) -> Self {
        Self {
            name,
            streaming: false,
            volume,
            muted,
            buffer_ms: 0,
            last_latency_ms: None,
            level: 0.0,
            last_packet: None,
            online: false,
            battery: None,
            now_playing: None,
            receiving_pc: false,
            pause_pc: true,
            features: 0,
            finding: false,
            battery_warned: false,
            recording: false,
            last_recording: None,
        }
    }

    pub fn playing(&self) -> bool {
        self.streaming && self.last_packet.is_some_and(|t| t.elapsed() < PLAYING_WINDOW)
    }
}

/// A text message sent through a phone.
#[derive(Clone, Debug)]
pub struct SmsOut {
    pub id: u64,
    pub to: String,
    pub text: String,
    /// None while waiting; Some("") when sent; Some(reason) when it failed.
    pub result: Option<String>,
}

/// State the UI reads.
#[derive(Default)]
pub struct HubState {
    /// Clipboard history (text and pictures), shared with the Clipboard page.
    pub clips: crate::cliphist::History,
    pub port: u16,
    pub pairing: Vec<PairingPrompt>,
    pub phones: HashMap<Fingerprint, PhoneView>,
    /// Paired phones (fingerprint, name), including ones not connected now.
    pub trusted: Vec<(Fingerprint, String)>,
    pub settings: Settings,
    pub error: Option<String>,
    /// Network announcement running (phones can find this PC).
    pub discoverable: bool,
    /// MPRIS reachable: auto-pause can work.
    pub media_control: bool,
    /// The PC's own media is playing.
    pub pc_playing: bool,
    pub pc_name: String,
    /// What the PC's own media player shows.
    pub pc_now_playing: Option<NowPlaying>,
    pub notes: Notes,
    /// Past notifications (saved), for the History list and search.
    pub history: History,
    /// Every phone app seen sending notifications, for the per-app filter.
    pub seen_apps: std::collections::BTreeSet<String>,
    /// An incoming call ringing in the headset: (phone, caller).
    pub ringing: Option<(Fingerprint, String)>,
    /// File transfers with phones, newest first.
    pub transfers: Vec<crate::transfer::Transfer>,
    /// Text messages sent from this PC through a phone, newest first.
    pub sms: Vec<SmsOut>,
    /// Why the global shortcuts don't work, if they don't.
    pub hotkeys_error: Option<String>,
    /// The system's dark mode, checked every few seconds (None: no preference).
    pub system_dark: Option<bool>,
    /// The window shows the mini player (set by the app or the tray).
    pub mini: bool,
}

// Commands are rare (user clicks), so the large Settings variant costs nothing that matters.
#[allow(clippy::large_enum_variant)]
pub enum HubCmd {
    Approve(Fingerprint, String),
    Reject(Fingerprint),
    SetVolume(Fingerprint, f32),
    SetMute(Fingerprint, bool),
    /// Remove a paired phone: it must pair again next time.
    Forget(Fingerprint),
    /// Replace the settings (persisted and applied).
    Settings(Settings),
    /// From the media thread: the PC's own media started or stopped.
    PcAudio(bool),
    /// From the media thread: what the PC's player shows changed.
    PcNowPlaying(Option<NowPlaying>),
    /// Press a media button on a phone's player.
    PhoneMedia(Fingerprint, MediaCmd),
    /// Start/stop sending the PC's sound to a phone.
    PcToPhone(Fingerprint, bool),
    StopRinging,
    /// Clear every notification here and on the phones.
    ClearNotes,
    /// Clear one notification here and on its phone.
    DismissNote(Fingerprint, String),
    /// Answer a phone notification (a chat message) with text.
    ReplyNote(Fingerprint, String, String),
    /// Make a phone ring loudly (find it), or stop.
    FindPhone(Fingerprint, bool),
    /// Forget the saved notification history.
    ClearHistory,
    /// Send a text message through a phone.
    SendSms(Fingerprint, String, String),
    /// Send these files to a phone.
    SendFiles(Fingerprint, Vec<std::path::PathBuf>),
    /// Stop a file transfer in progress.
    CancelTransfer(u64),
    /// Start or stop recording a phone's sound to a WAV file.
    Record(Fingerprint, bool),
    /// From the clipboard thread: the PC copied text; send it to the phones.
    ClipboardOut(String),
    /// Put this on the PC clipboard (from the Clipboard page).
    ClipboardSet(String),
    ClipboardSetPng(Vec<u8>),
    /// A picture copied on the PC, as PNG.
    ClipboardImageOut(Vec<u8>),
    /// From the media thread: the PC player's position and track length, ms.
    PcProgress(u64, u64),
    /// From the media thread: the PC's output volume and mute.
    PcVolume(f32, bool),
    /// Panic button: stop PC sound to phones, stop ringing, mute every phone, unmute the PC.
    StopAll,
    /// Show a desktop notification (e.g. "update ready").
    Notify {
        key: String,
        title: String,
        body: String,
    },
}

struct PipelineHandle {
    conn: u64,
    volume: Arc<AtomicU32>,
    /// Equalizer, normalizer and output device; the pipeline picks up changes as it plays.
    sound: Arc<Mutex<crate::dsp::SoundSettings>>,
    /// Recording to a WAV file while true.
    recording: Arc<AtomicBool>,
    markers: std::sync::mpsc::Sender<u64>,
    stop: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct Hub {
    pub state: Arc<Mutex<HubState>>,
    pub cmds: mpsc::UnboundedSender<HubCmd>,
}

impl Hub {
    /// Sends files to the phone that is playing, else the first connected one that can take
    /// files. Does nothing when no phone can.
    pub fn send_files_to_best_phone(&self, paths: Vec<std::path::PathBuf>) {
        let target = {
            let st = self.state.lock().unwrap();
            let mut able: Vec<_> = st.phones.iter().filter(|(_, v)| v.online && v.features >= 1).collect();
            able.sort_by_key(|(_, v)| (!v.playing(), v.name.clone()));
            able.first().map(|(fp, _)| **fp)
        };
        if let Some(fp) = target {
            let _ = self.cmds.send(HubCmd::SendFiles(fp, paths));
        }
    }

    /// Starts the server on the current tokio runtime. `repaint` is called on every change.
    pub fn start(settings: Settings, auto_approve: bool, repaint: Arc<dyn Fn() + Send + Sync>) -> Hub {
        let state = Arc::new(Mutex::new(HubState {
            settings: settings.clone(),
            pc_name: pc_name_for(&settings),
            clips: crate::cliphist::History::load(),
            ..Default::default()
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let media = crate::media::spawn_watcher(state.clone(), tx.clone(), repaint.clone());
        let (st, out, out2) = (state.clone(), tx.clone(), tx.clone());
        let clipboard = crate::clipboard::spawn(
            crate::clipboard::Shared::default(),
            move || st.lock().map(|s| s.settings.clipboard_sync).unwrap_or(false),
            move |text| {
                let _ = out.send(HubCmd::ClipboardOut(text));
            },
            move |png| {
                let _ = out2.send(HubCmd::ClipboardImageOut(png));
            },
        );
        tokio::spawn(run(state.clone(), rx, settings, auto_approve, repaint, media, clipboard));
        Hub { state, cmds: tx }
    }
}

/// The computer's own name: COMPUTERNAME on Windows, the hostname on Linux.
pub fn system_pc_name() -> String {
    let from_env = |k: &str| std::env::var(k).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    #[cfg(windows)]
    let found = from_env("COMPUTERNAME");
    #[cfg(not(windows))]
    let found = ["/etc/hostname", "/proc/sys/kernel/hostname"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .or_else(|| from_env("HOSTNAME"));
    found.unwrap_or_else(|| if cfg!(windows) { "Windows PC".into() } else { "Linux PC".into() })
}

/// The name phones see: the user's chosen name, or the computer's own name.
pub fn pc_name_for(settings: &Settings) -> String {
    let custom: String = settings.pc_name.trim().chars().take(40).collect();
    if custom.is_empty() { system_pc_name() } else { custom }
}

async fn run(
    state: Arc<Mutex<HubState>>,
    mut cmds: mpsc::UnboundedReceiver<HubCmd>,
    mut settings: Settings,
    auto_approve: bool,
    repaint: Arc<dyn Fn() + Send + Sync>,
    media: std::sync::mpsc::Sender<crate::media::MediaReq>,
    clipboard: crate::clipboard::Writer,
) {
    let dir = crate::settings::config_dir();
    crate::pc_capture::recover_stale_mute(&dir);
    {
        let mut h = History::load(&dir.join("history.json"));
        h.prune(settings.history_days, chrono::Utc::now().timestamp());
        let mut st = state.lock().unwrap();
        st.seen_apps = h.items.iter().map(|p| p.app.clone()).collect();
        st.history = h;
    }
    let alerts = Alerts::start();
    alerts.send(Alert::Loudness(settings.alert_volume));
    let id = match DeviceIdentity::load_or_create(&dir, &pc_name_for(&settings)) {
        Ok(id) => id,
        Err(e) => return fail(&state, &repaint, format!("identity: {e}")),
    };
    let trust = match TrustStore::load(&dir.join("trusted.json")) {
        Ok(t) => Arc::new(RwLock::new(t)),
        Err(e) => return fail(&state, &repaint, format!("trusted devices: {e}")),
    };
    let id_fp_hex = id.fingerprint().to_hex();
    let mut server = match ReceiverServer::bind(settings.port, id, trust.clone(), pc_name_for(&settings)).await {
        Ok(s) => s,
        Err(e) => return fail(&state, &repaint, format!("cannot listen on UDP {}: {e}", settings.port)),
    };
    let mut events = server.take_events().expect("events");
    let ctl = server.control_handle();
    let mut incoming: HashMap<Fingerprint, hb_core::files::Incoming> = HashMap::new();
    // Clipboard pictures in flight (by transfer id) and their own receivers.
    let mut clip_ids: std::collections::HashSet<u64> = Default::default();
    let mut clip_incoming: HashMap<Fingerprint, hb_core::files::Incoming> = HashMap::new();
    let fp_hex = id_fp_hex;
    let port = server.local_port();
    let mut advertiser = None;
    {
        let mut st = state.lock().unwrap();
        st.port = port;
        st.trusted = trusted_list(&trust);
    }
    apply_discovery(&state, &settings, &mut advertiser, &fp_hex, port);
    repaint();
    let mut pipelines: HashMap<Fingerprint, PipelineHandle> = HashMap::new();
    let settings_path = dir.join("settings.json");
    let mut pc_playing = false;
    let mut pc_np: Option<NowPlaying> = None;
    let mut pc_progress: Option<(u64, u64)> = None;
    let mut pc_vol: Option<(f32, bool)> = None;
    // Live connections per phone. A phone can hold more than one (an iPhone's app and its
    // broadcast extension, or a new connection before the old one timed out); it is offline
    // only when the last one ends.
    let mut online: HashMap<Fingerprint, std::collections::HashSet<u64>> = HashMap::new();
    let (dg_tx, mut dg_rx) = mpsc::unbounded_channel::<Bytes>();
    let mut share = PcShare::default();
    // When each phone connected, to tell its automatic "resume PC sound" request from a real tap.
    let mut connected_at: HashMap<Fingerprint, std::time::Instant> = HashMap::new();
    // Settings change many times a second while a slider is dragged: write them at most
    // twice a second, not on every change.
    let mut dirty = false;
    let mut save_tick = tokio::time::interval(SAVE_EVERY);
    save_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = save_tick.tick() => {
                if dirty {
                    dirty = false;
                    if let Err(e) = settings.save(&settings_path) {
                        eprintln!("saving settings: {e}");
                    }
                }
                continue;
            }
            ev = events.recv() => {
                let Some(ev) = ev else { break };
                match ev {
                    ReceiverEvent::PairingRequest { fp, name, code } => {
                        eprintln!("pairing request from {name}: code {code}");
                        if auto_approve {
                            server.approve(fp, name);
                            state.lock().unwrap().trusted = trusted_list(&trust);
                        } else {
                            let mut st = state.lock().unwrap();
                            st.pairing.retain(|p| p.fp != fp);
                            st.pairing.push(PairingPrompt { fp, name, code });
                        }
                    }
                    ReceiverEvent::PairingEnded { fp } => {
                        state.lock().unwrap().pairing.retain(|p| p.fp != fp);
                    }
                    ReceiverEvent::PhoneConnected { fp, conn, name, config, audio } => {
                        eprintln!("{name} streaming ({} ms frames)", config.frame_ms);
                        connected_at.insert(fp, std::time::Instant::now());
                        if let Some(old) = pipelines.remove(&fp) {
                            old.stop.store(true, Ordering::Relaxed);
                        }
                        let hex = fp.to_hex();
                        let volume = *settings.volume_per_phone.get(&hex).unwrap_or(&settings.default_volume);
                        let muted = settings.muted_phones.contains(&hex);
                        let sound = settings.sound_per_phone.get(&hex).cloned().unwrap_or_default();
                        let mut handle = spawn_pipeline(fp, name.clone(), config, settings.latency_mode, audio, effective(volume, muted), sound, state.clone(), repaint.clone());
                        handle.conn = conn;
                        pipelines.insert(fp, handle);
                        {
                            let mut st = state.lock().unwrap();
                            let v = st.phones.entry(fp).or_insert_with(|| PhoneView::new(name.clone(), volume, muted));
                            v.name = name;
                            v.streaming = true;
                            v.online = true;
                            v.last_packet = None;
                        }
                        // Re-applies the echo rule (muted here while it receives PC sound).
                        set_volume(fp, None, None, &mut settings, &pipelines, &state);
                        server.send_to(fp, ControlMsg::PcAudio { playing: pc_playing && settings.pause_phone_when_pc_plays });
                    }
                    ReceiverEvent::PhoneDisconnected { fp, conn } => {
                        // A late disconnect from an older connection must not stop the current stream.
                        if pipelines.get(&fp).is_none_or(|p| p.conn != conn) {
                            continue;
                        }
                        if let Some(p) = pipelines.remove(&fp) {
                            p.stop.store(true, Ordering::Relaxed);
                        }
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.streaming = false;
                            v.level = 0.0;
                        }
                    }
                    ReceiverEvent::Marker { fp, arrival_us, .. } => {
                        if let Some(p) = pipelines.get(&fp) {
                            let _ = p.markers.send(arrival_us);
                        }
                    }
                    ReceiverEvent::RemoteVolume { fp, volume } => {
                        set_volume(fp, Some(volume), None, &mut settings, &pipelines, &state);
                        dirty = true;
                    }
                    ReceiverEvent::RemoteMute { fp, muted } => {
                        set_volume(fp, None, Some(muted), &mut settings, &pipelines, &state);
                        dirty = true;
                    }
                    ReceiverEvent::PhoneOnline { fp, conn, name, features } => {
                        online.entry(fp).or_default().insert(conn);
                        let hex = fp.to_hex();
                        let volume = *settings.volume_per_phone.get(&hex).unwrap_or(&settings.default_volume);
                        let muted = settings.muted_phones.contains(&hex);
                        {
                            let mut st = state.lock().unwrap();
                            let v = st.phones.entry(fp).or_insert_with(|| PhoneView::new(name.clone(), volume, muted));
                            v.name = name;
                            v.online = true;
                            v.features = features;
                        }
                        server.send_to(fp, ControlMsg::PcAudio { playing: pc_playing && settings.pause_phone_when_pc_plays });
                        if let Some(np) = &pc_np {
                            server.send_to(fp, now_playing_msg(np));
                        }
                        if let Some((position_ms, length_ms)) = pc_progress {
                            server.send_to(fp, ControlMsg::Progress { position_ms, length_ms });
                        }
                        if let Some((level, muted)) = pc_vol {
                            server.send_to(fp, ControlMsg::PcVolume { level, muted });
                        }
                    }
                    ReceiverEvent::PhoneOffline { fp, conn } => {
                        if !still_online_after(&mut online, fp, conn) {
                            // Other connections of this phone are still alive.
                            continue;
                        }
                        share.set(fp, false, &server, &dg_tx, &settings, &dir);
                        if let Some(mut inc) = incoming.remove(&fp) {
                            for e in inc.abort_all() {
                                if let hb_core::files::Event::Failed { id, reason, .. } = e {
                                    crate::transfer::update(&state, id, |t| t.status = crate::transfer::Status::Failed(reason));
                                }
                            }
                        }
                        if let Some(p) = pipelines.remove(&fp) {
                            p.stop.store(true, Ordering::Relaxed);
                        }
                        let mut st = state.lock().unwrap();
                        if st.ringing.as_ref().is_some_and(|(f, _)| *f == fp) {
                            st.ringing = None;
                            alerts.send(Alert::StopAll);
                        }
                        if let Some(v) = st.phones.get_mut(&fp) {
                            v.online = false;
                            v.streaming = false;
                            v.receiving_pc = false;
                            v.level = 0.0;
                            v.now_playing = None;
                        }
                    }
                    ReceiverEvent::Notify { fp, id, app, title, text, call } => {
                        let key = format!("{}:{id}", fp.to_hex());
                        let phone = state.lock().unwrap().phones.get(&fp).map(|v| v.name.clone()).unwrap_or_default();
                        eprintln!("notify: {app} from {phone} (call: {call})");
                        {
                            let mut st = state.lock().unwrap();
                            st.seen_apps.insert(app.clone());
                            let now = chrono::Utc::now().timestamp();
                            st.history.add(Past { phone: phone.clone(), app: app.clone(), title: title.clone(), text: text.clone(), call, at: now }, settings.history_days, now);
                            let _ = st.history.save(&dir.join("history.json"));
                        }
                        // Blocked apps don't reach the PC at all (calls always do).
                        if !call && settings.blocked_apps.iter().any(|a| a.eq_ignore_ascii_case(&app)) {
                            continue;
                        }
                        let quiet = settings.quiet_hours && {
                            use chrono::Timelike;
                            let t = chrono::Local::now();
                            crate::notes::in_quiet_hours(settings.quiet_start, settings.quiet_end, (t.hour() * 60 + t.minute()) as u16)
                        };
                        let silenced = quiet && !(call && settings.quiet_allow_calls);
                        let receiving = share.targets.contains(&fp) || silenced;
                        if call {
                            if settings.ring_on_calls && !receiving {
                                alerts.send(Alert::Ring(key.clone()));
                            }
                            state.lock().unwrap().ringing = Some((fp, title.clone()));
                        } else {
                            // The same notification turned into a non-call (answered): stop ringing.
                            alerts.send(Alert::StopRing(key.clone()));
                            {
                                let mut st = state.lock().unwrap();
                                let was_call = st.notes.list().iter().any(|n| n.fp == fp && n.id == id && n.call);
                                if was_call && st.ringing.as_ref().is_some_and(|(f, _)| *f == fp) {
                                    st.ringing = None;
                                }
                            }
                            if settings.notify_sound && !receiving {
                                alerts.send(Alert::Chime);
                            }
                        }
                        if settings.notify_desktop && !silenced {
                            let head = if call { format!("Incoming call · {phone}") } else { format!("{app} · {phone}") };
                            let body = if text.is_empty() { title.clone() } else { format!("{title}\n{text}") };
                            alerts.send(Alert::Show { key, title: head, body, urgent: call || settings.notify_persistent });
                        }
                        let mut st = state.lock().unwrap();
                        let can_reply = st.notes.list().iter().any(|n| n.fp == fp && n.id == id && n.can_reply);
                        st.notes.push(Note { fp, phone, id, app, title, text, call, at: Instant::now(), can_reply });
                    }
                    ReceiverEvent::File { fp, msg } => {
                        // Clipboard pictures come over the file channel but are never downloads.
                        let clip_offer = matches!(&msg, ControlMsg::FileOffer { name, .. } if name.starts_with(crate::clipboard::IMAGE_PREFIX));
                        if clip_offer && !settings.clipboard_sync {
                            if let ControlMsg::FileOffer { id, .. } = msg {
                                server.send_to(fp, ControlMsg::FileCancel { id });
                            }
                            continue;
                        }
                        if clip_offer && let ControlMsg::FileOffer { id, .. } = &msg {
                            clip_ids.insert(*id);
                        }
                        let is_clip = match &msg {
                            ControlMsg::FileOffer { id, .. } | ControlMsg::FileChunk { id, .. } | ControlMsg::FileDone { id } | ControlMsg::FileCancel { id } => clip_ids.contains(id),
                            _ => false,
                        };
                        if is_clip {
                            let inc = clip_incoming.entry(fp).or_insert_with(|| hb_core::files::Incoming::new(crate::transfer::clip_dir()));
                            match inc.handle(&msg) {
                                Some(hb_core::files::Event::Saved { id, path }) => {
                                    clip_ids.remove(&id);
                                    if let Ok(png) = std::fs::read(&path) {
                                        state.lock().unwrap().clips.add_png(&png, true);
                                        clipboard.set_png(png);
                                        repaint();
                                    }
                                    let _ = std::fs::remove_file(&path);
                                }
                                Some(hb_core::files::Event::Failed { id, .. }) => {
                                    clip_ids.remove(&id);
                                }
                                _ => {}
                            }
                            continue;
                        }
                        if !settings.accept_files {
                            if let ControlMsg::FileOffer { id, .. } = msg {
                                server.send_to(fp, ControlMsg::FileCancel { id });
                            }
                            continue;
                        }
                        let phone = state.lock().unwrap().phones.get(&fp).map(|v| v.name.clone()).unwrap_or_default();
                        let inc = incoming.entry(fp).or_insert_with(|| hb_core::files::Incoming::new(crate::transfer::inbox_dir()));
                        use crate::transfer::{Status, Transfer};
                        use hb_core::files::Event as F;
                        match inc.handle(&msg) {
                            Some(F::Started { id, name, size }) => {
                                crate::transfer::upsert(&state, Transfer { id, phone, name, size, done: 0, incoming: true, status: Status::Active })
                            }
                            Some(F::Progress { id, received, .. }) => crate::transfer::update(&state, id, |t| t.done = received),
                            Some(F::Saved { id, path }) => {
                                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                crate::transfer::update(&state, id, |t| {
                                    t.done = t.size;
                                    t.status = Status::Saved(path.clone());
                                });
                                alerts.send(Alert::Show {
                                    key: format!("file:{id}"),
                                    title: format!("{name} from {phone}"),
                                    body: format!("Saved in {}", crate::transfer::inbox_dir().display()),
                                    urgent: false,
                                });
                            }
                            Some(F::Failed { id, name, reason }) => {
                                if state.lock().unwrap().transfers.iter().any(|t| t.id == id) {
                                    crate::transfer::update(&state, id, |t| t.status = Status::Failed(reason));
                                } else {
                                    crate::transfer::upsert(&state, Transfer { id, phone, name, size: 0, done: 0, incoming: true, status: Status::Failed(reason) });
                                }
                            }
                            None => {}
                        }
                        repaint();
                    }
                    ReceiverEvent::SmsResult { id, error, .. } => {
                        if let Some(m) = state.lock().unwrap().sms.iter_mut().find(|m| m.id == id) {
                            m.result = Some(error);
                        }
                        repaint();
                    }
                    ReceiverEvent::Clipboard { text, .. } => {
                        if settings.clipboard_sync {
                            state.lock().unwrap().clips.add_text(&text, true);
                            clipboard.set(text);
                            repaint();
                        }
                    }
                    ReceiverEvent::NotifyActions { fp, id, can_reply } => {
                        state.lock().unwrap().notes.set_can_reply(fp, &id, can_reply);
                    }
                    ReceiverEvent::NotifyRemoved { fp, id } => {
                        let key = format!("{}:{id}", fp.to_hex());
                        alerts.send(Alert::StopRing(key.clone()));
                        alerts.send(Alert::Close(key));
                        let mut st = state.lock().unwrap();
                        let was_call = st.notes.list().iter().any(|n| n.fp == fp && n.id == id && n.call);
                        if was_call && st.ringing.as_ref().is_some_and(|(f, _)| *f == fp) {
                            st.ringing = None;
                        }
                        st.notes.remove(fp, &id);
                    }
                    ReceiverEvent::NowPlaying { fp, app, title, artist, playing } => {
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.now_playing = (!title.is_empty() || playing).then_some(NowPlaying { app, title, artist, playing });
                        }
                    }
                    ReceiverEvent::PausePcMedia { fp, on } => {
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.pause_pc = on;
                        }
                    }
                    ReceiverEvent::Battery { fp, percent, charging } => {
                        let mut st = state.lock().unwrap();
                        if let Some(v) = st.phones.get_mut(&fp) {
                            v.battery = Some((percent, charging));
                            let (warn, armed) = low_battery(settings.low_battery_warn, percent, charging, v.battery_warned);
                            v.battery_warned = armed;
                            if warn {
                                let name = v.name.clone();
                                drop(st);
                                alerts.send(Alert::Show {
                                    key: format!("{}:battery", fp.to_hex()),
                                    title: format!("{name} battery low · {percent}%"),
                                    body: "Plug the phone in to keep streaming.".into(),
                                    urgent: false,
                                });
                            }
                        }
                    }
                    ReceiverEvent::MediaCommand { cmd, .. } => {
                        let _ = media.send(crate::media::MediaReq::Cmd(cmd));
                    }
                    ReceiverEvent::SeekTo { position_ms, .. } => {
                        let _ = media.send(crate::media::MediaReq::SeekTo(position_ms));
                    }
                    ReceiverEvent::SetPcVolume { level, .. } => {
                        tokio::task::spawn_blocking(move || crate::pc_capture::set_pc_volume(level));
                    }
                    ReceiverEvent::RequestPcAudio { fp, on } => {
                        let just_connected = connected_at.get(&fp).is_some_and(|t| t.elapsed() < AUTO_RESUME_WINDOW);
                        if on && just_connected && !settings.share_pc_on_connect {
                            // The phone re-sent its saved choice on connect; keep PC sound off until asked.
                            eprintln!("ignoring automatic PC sound request on connect");
                            server.send_to(fp, ControlMsg::PcStreamStop);
                            continue;
                        }
                        share.set(fp, on, &server, &dg_tx, &settings, &dir);
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.receiving_pc = share.targets.contains(&fp);
                        }
                        set_volume(fp, None, None, &mut settings, &pipelines, &state);
                    }
                }
                repaint();
            }
            Some(pkt) = dg_rx.recv() => {
                for fp in &share.targets {
                    server.send_datagram(*fp, pkt.clone());
                }
                continue;
            }
            cmd = cmds.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    HubCmd::Approve(fp, name) => {
                        server.approve(fp, name);
                        let mut st = state.lock().unwrap();
                        st.pairing.retain(|p| p.fp != fp);
                        st.trusted = trusted_list(&trust);
                    }
                    HubCmd::Reject(fp) => {
                        server.reject(fp);
                        state.lock().unwrap().pairing.retain(|p| p.fp != fp);
                    }
                    HubCmd::SetVolume(fp, v) => {
                        set_volume(fp, Some(v), None, &mut settings, &pipelines, &state);
                        dirty = true;
                    }
                    HubCmd::SetMute(fp, m) => {
                        set_volume(fp, None, Some(m), &mut settings, &pipelines, &state);
                        dirty = true;
                    }
                    HubCmd::Forget(fp) => {
                        share.set(fp, false, &server, &dg_tx, &settings, &dir);
                        server.disconnect(fp);
                        {
                            let mut t = trust.write().unwrap();
                            t.remove(&fp);
                            let _ = t.save();
                        }
                        if let Some(p) = pipelines.remove(&fp) {
                            p.stop.store(true, Ordering::Relaxed);
                        }
                        let hex = fp.to_hex();
                        settings.volume_per_phone.remove(&hex);
                        settings.muted_phones.retain(|h| *h != hex);
                        dirty = true;
                        let mut st = state.lock().unwrap();
                        st.phones.remove(&fp);
                        st.trusted = trusted_list(&trust);
                        st.settings = settings.clone();
                    }
                    HubCmd::Settings(new) => {
                        let pause_phone_changed = new.pause_phone_when_pc_plays != settings.pause_phone_when_pc_plays;
                        let renamed = pc_name_for(&new) != pc_name_for(&settings);
                        settings = new;
                        for (fp, p) in &pipelines {
                            let want = settings.sound_per_phone.get(&fp.to_hex()).cloned().unwrap_or_default();
                            *p.sound.lock().unwrap() = want;
                        }
                        if renamed {
                            // Re-announce under the new name so phones' PC lists update.
                            let name = pc_name_for(&settings);
                            server.set_name(name.clone());
                            state.lock().unwrap().pc_name = name;
                            advertiser = None;
                        }
                        dirty = true;
                        state.lock().unwrap().settings = settings.clone();
                        apply_discovery(&state, &settings, &mut advertiser, &fp_hex, port);
                        share.apply_mute(&settings, &dir);
                        alerts.send(Alert::Loudness(settings.alert_volume));
                        if pause_phone_changed {
                            server.broadcast(ControlMsg::PcAudio { playing: pc_playing && settings.pause_phone_when_pc_plays });
                        }
                    }
                    HubCmd::PcAudio(playing) => {
                        pc_playing = playing;
                        state.lock().unwrap().pc_playing = playing;
                        server.broadcast(ControlMsg::PcAudio { playing: playing && settings.pause_phone_when_pc_plays });
                    }
                    HubCmd::PcNowPlaying(np) => {
                        server.broadcast(np.as_ref().map(now_playing_msg).unwrap_or(ControlMsg::NowPlaying {
                            app: String::new(),
                            title: String::new(),
                            artist: String::new(),
                            playing: false,
                        }));
                        state.lock().unwrap().pc_now_playing = np.clone();
                        pc_np = np;
                    }
                    HubCmd::PhoneMedia(fp, cmd) => server.send_to(fp, ControlMsg::MediaCommand { cmd }),
                    HubCmd::PcToPhone(fp, on) => {
                        share.set(fp, on, &server, &dg_tx, &settings, &dir);
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.receiving_pc = share.targets.contains(&fp);
                        }
                        set_volume(fp, None, None, &mut settings, &pipelines, &state);
                    }
                    HubCmd::StopRinging => {
                        alerts.send(Alert::StopAll);
                        state.lock().unwrap().ringing = None;
                    }
                    HubCmd::ClearNotes => {
                        let mut st = state.lock().unwrap();
                        for n in st.notes.list() {
                            if !n.call {
                                server.send_to(n.fp, ControlMsg::DismissNotify { id: n.id.clone() });
                                alerts.send(Alert::Close(format!("{}:{}", n.fp.to_hex(), n.id)));
                            }
                        }
                        st.notes.clear();
                    }
                    HubCmd::DismissNote(fp, id) => {
                        server.send_to(fp, ControlMsg::DismissNotify { id: id.clone() });
                        alerts.send(Alert::Close(format!("{}:{id}", fp.to_hex())));
                        state.lock().unwrap().notes.remove(fp, &id);
                    }
                    HubCmd::ReplyNote(fp, id, text) => {
                        let text: String = text.trim().chars().take(2000).collect();
                        if !text.is_empty() {
                            server.send_to(fp, ControlMsg::ReplyNotify { id, text });
                        }
                    }
                    HubCmd::FindPhone(fp, on) => {
                        server.send_to(fp, ControlMsg::FindPhone { on });
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.finding = on;
                        }
                    }
                    HubCmd::SendSms(fp, to, text) => {
                        let id = hb_core::files::new_id();
                        let mut st = state.lock().unwrap();
                        st.sms.insert(0, SmsOut { id, to: to.clone(), text: text.clone(), result: None });
                        st.sms.truncate(20);
                        drop(st);
                        server.send_to(fp, ControlMsg::SendSms { id, to, text });
                        // No answer (phone gone, or an app that can't send texts): say so.
                        let st = state.clone();
                        let rp = repaint.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            if let Some(m) = st.lock().unwrap().sms.iter_mut().find(|m| m.id == id && m.result.is_none()) {
                                m.result = Some("no answer from the phone".into());
                            }
                            rp();
                        });
                    }
                    HubCmd::SendFiles(fp, paths) => {
                        let phone = state.lock().unwrap().phones.get(&fp).map(|v| v.name.clone()).unwrap_or_default();
                        crate::transfer::spawn_send(ctl.clone(), state.clone(), fp, phone, paths, repaint.clone());
                    }
                    HubCmd::CancelTransfer(id) => {
                        let mut fp_of = None;
                        crate::transfer::update(&state, id, |t| {
                            if t.status == crate::transfer::Status::Active {
                                t.status = crate::transfer::Status::Failed("cancelled".into());
                            }
                        });
                        for (fp, inc) in incoming.iter_mut() {
                            if inc.handle(&ControlMsg::FileCancel { id }).is_some() {
                                fp_of = Some(*fp);
                            }
                        }
                        if let Some(fp) = fp_of {
                            server.send_to(fp, ControlMsg::FileCancel { id });
                        }
                    }
                    HubCmd::Record(fp, on) => {
                        if let Some(p) = pipelines.get(&fp) {
                            p.recording.store(on, Ordering::Relaxed);
                        }
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.recording = on && pipelines.contains_key(&fp);
                        }
                    }
                    HubCmd::ClipboardOut(text) => {
                        if settings.clipboard_sync {
                            state.lock().unwrap().clips.add_text(&text, false);
                            server.broadcast(ControlMsg::Clipboard { text });
                            repaint();
                        }
                    }
                    HubCmd::ClipboardSet(text) => clipboard.set(text),
                    HubCmd::ClipboardSetPng(png) => clipboard.set_png(png),
                    HubCmd::ClipboardImageOut(png) => {
                        if settings.clipboard_sync {
                            state.lock().unwrap().clips.add_png(&png, false);
                            repaint();
                            let fps: Vec<Fingerprint> = state.lock().unwrap().phones.iter().filter(|(_, v)| v.online && v.features >= 1).map(|(fp, _)| *fp).collect();
                            let ctl = server.control_handle();
                            std::thread::spawn(move || {
                                let name = format!("{}{}.png", crate::clipboard::IMAGE_PREFIX, hb_core::files::new_id());
                                for fp in fps {
                                    let mut send = |m: ControlMsg| {
                                        if matches!(m, ControlMsg::FileChunk { .. }) {
                                            std::thread::sleep(std::time::Duration::from_millis(6));
                                        }
                                        ctl.send_to(fp, m)
                                    };
                                    let _ = hb_core::files::send_reader(&mut std::io::Cursor::new(&png), &name, png.len() as u64, hb_core::files::new_id(), &mut send);
                                }
                            });
                        }
                    }
                    HubCmd::ClearHistory => {
                        let mut st = state.lock().unwrap();
                        st.history.items.clear();
                        let _ = st.history.save(&dir.join("history.json"));
                    }
                    HubCmd::PcProgress(position_ms, length_ms) => {
                        pc_progress = Some((position_ms, length_ms));
                        server.broadcast(ControlMsg::Progress { position_ms, length_ms });
                    }
                    HubCmd::PcVolume(level, muted) => {
                        pc_vol = Some((level, muted));
                        server.broadcast(ControlMsg::PcVolume { level, muted });
                    }
                    HubCmd::Notify { key, title, body } => {
                        alerts.send(Alert::Show { key, title, body, urgent: false });
                    }
                    HubCmd::StopAll => {
                        for fp in share.targets.clone() {
                            share.set(fp, false, &server, &dg_tx, &settings, &dir);
                            if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                                v.receiving_pc = false;
                            }
                        }
                        crate::pc_capture::recover_stale_mute(&dir);
                        alerts.send(Alert::StopAll);
                        state.lock().unwrap().ringing = None;
                        let fps: Vec<_> = state.lock().unwrap().phones.keys().copied().collect();
                        for fp in fps {
                            set_volume(fp, None, Some(true), &mut settings, &pipelines, &state);
                        }
                        dirty = true;
                    }
                }
                repaint();
            }
        }
    }
}

fn effective(volume: f32, muted: bool) -> f32 {
    if muted { 0.0 } else { volume }
}

/// Updates a phone's volume and/or mute everywhere: pipeline, UI view, settings.
fn set_volume(
    fp: Fingerprint,
    volume: Option<f32>,
    muted: Option<bool>,
    settings: &mut Settings,
    pipelines: &HashMap<Fingerprint, PipelineHandle>,
    state: &Arc<Mutex<HubState>>,
) {
    let hex = fp.to_hex();
    if let Some(v) = volume {
        settings.volume_per_phone.insert(hex.clone(), hb_core::audio::Limiter::clamp_volume(v));
    }
    if let Some(m) = muted {
        settings.muted_phones.retain(|h| *h != hex);
        if m {
            settings.muted_phones.push(hex.clone());
        }
    }
    let v = *settings.volume_per_phone.get(&hex).unwrap_or(&settings.default_volume);
    let m = settings.muted_phones.contains(&hex);
    let mut st = state.lock().unwrap();
    // A phone listening to the PC is silent here: its audio would loop back through the capture.
    let receiving = st.phones.get(&fp).is_some_and(|v| v.receiving_pc);
    if let Some(p) = pipelines.get(&fp) {
        p.volume.store(effective(v, m || receiving).to_bits(), Ordering::Relaxed);
    }
    if let Some(view) = st.phones.get_mut(&fp) {
        view.volume = v;
        view.muted = m;
    }
    st.settings = settings.clone();
}

fn now_playing_msg(np: &NowPlaying) -> ControlMsg {
    ControlMsg::NowPlaying { app: np.app.clone(), title: np.title.clone(), artist: np.artist.clone(), playing: np.playing }
}

/// Requests to start PC sound this soon after a phone connects count as automatic.
const AUTO_RESUME_WINDOW: std::time::Duration = std::time::Duration::from_secs(4);

#[derive(Debug, PartialEq, Eq)]

enum ShareStep {
    StartCapture,
    SendStart,
    SendStop,
    StopCapture,
}

/// What to do when phone `fp` asks to start (`on`) or stop hearing the PC. A repeated start
/// still re-sends `PcStreamStart`: after a reconnect the phone's new session needs it.
fn share_steps(targets: &mut HashSet<Fingerprint>, capturing: bool, fp: Fingerprint, on: bool) -> Vec<ShareStep> {
    let mut steps = Vec::new();
    if on {
        if !capturing {
            steps.push(ShareStep::StartCapture);
        }
        targets.insert(fp);
        steps.push(ShareStep::SendStart);
    } else if targets.remove(&fp) {
        steps.push(ShareStep::SendStop);
        if targets.is_empty() && capturing {
            steps.push(ShareStep::StopCapture);
        }
    }
    steps
}

/// PC sound shared to phones: one capture feeds every phone that asked for it.
#[derive(Default)]
struct PcShare {
    targets: HashSet<Fingerprint>,
    capture: Option<PcCapture>,
    mute: Option<SinkMute>,
}

impl PcShare {
    fn set(&mut self, fp: Fingerprint, on: bool, server: &ReceiverServer, dg: &mpsc::UnboundedSender<Bytes>, settings: &Settings, dir: &std::path::Path) {
        for step in share_steps(&mut self.targets, self.capture.is_some(), fp, on) {
            match step {
                ShareStep::StartCapture => {
                    let tx = dg.clone();
                    match PcCapture::start(move |b| {
                        let _ = tx.send(b);
                    }) {
                        Ok(c) => self.capture = Some(c),
                        Err(e) => {
                            eprintln!("PC capture: {e}");
                            self.targets.remove(&fp);
                            break;
                        }
                    }
                }
                ShareStep::SendStart => server.send_to(fp, ControlMsg::PcStreamStart { config: crate::pc_capture::config() }),
                ShareStep::SendStop => server.send_to(fp, ControlMsg::PcStreamStop),
                ShareStep::StopCapture => self.capture = None,
            }
        }
        self.apply_mute(settings, dir);
    }

    /// The PC's own output is silenced exactly while it sends to some phone and the setting is on.
    fn apply_mute(&mut self, settings: &Settings, dir: &std::path::Path) {
        let want = !self.targets.is_empty() && settings.mute_pc_while_sending;
        if want && self.mute.is_none() {
            self.mute = Some(SinkMute::engage(dir));
        } else if !want {
            self.mute = None;
        }
    }
}

fn trusted_list(trust: &Arc<RwLock<TrustStore>>) -> Vec<(Fingerprint, String)> {
    let mut v: Vec<_> = trust.read().unwrap().list().into_iter().map(|d| (d.fingerprint, d.name)).collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

fn apply_discovery(state: &Arc<Mutex<HubState>>, settings: &Settings, advertiser: &mut Option<crate::discovery::Advertiser>, fp_hex: &str, port: u16) {
    if settings.discoverable && advertiser.is_none() {
        match crate::discovery::Advertiser::start(&pc_name_for(settings), fp_hex, port) {
            Ok(a) => *advertiser = Some(a),
            Err(e) => eprintln!("discovery: {e}"),
        }
    } else if !settings.discoverable {
        *advertiser = None;
    }
    state.lock().unwrap().discoverable = advertiser.is_some();
}

fn fail(state: &Arc<Mutex<HubState>>, repaint: &Arc<dyn Fn() + Send + Sync>, msg: String) {
    eprintln!("{msg}");
    state.lock().unwrap().error = Some(msg);
    repaint();
}

fn mono_us(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

#[allow(clippy::too_many_arguments)]
/// Forgets connection `conn` of `fp`; true when it was the phone's last one.
fn still_online_after(online: &mut HashMap<Fingerprint, std::collections::HashSet<u64>>, fp: Fingerprint, conn: u64) -> bool {
    let Some(set) = online.get_mut(&fp) else { return false };
    if !set.remove(&conn) {
        return false;
    }
    if set.is_empty() {
        online.remove(&fp);
        true
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
/// Closes a recording and tells the UI where it went.
fn finish_recording(w: Option<crate::record::WavWriter>, state: &Arc<Mutex<HubState>>, fp: Fingerprint) {
    let Some(w) = w else { return };
    match w.finish() {
        Ok(path) => {
            if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                v.last_recording = Some(path);
            }
        }
        Err(e) => eprintln!("recording: {e}"),
    }
}

/// Low-battery rule: (show a warning now, warned state to keep). Warns once per drop to
/// `limit`; charging or climbing 5 % above the limit re-arms it. `limit` 0 = off.
fn low_battery(limit: u8, percent: u8, charging: bool, warned: bool) -> (bool, bool) {
    if limit == 0 || charging || percent > limit.saturating_add(5) {
        return (false, false);
    }
    if percent <= limit && !warned {
        return (true, true);
    }
    (false, warned)
}

#[cfg(test)]
mod battery_tests {
    use super::low_battery;

    #[test]
    fn warns_once_per_drop_and_rearms() {
        assert_eq!(low_battery(15, 40, false, false), (false, false));
        assert_eq!(low_battery(15, 15, false, false), (true, true));
        assert_eq!(low_battery(15, 12, false, true), (false, true), "no repeat while still low");
        assert_eq!(low_battery(15, 12, true, true), (false, false), "charging re-arms");
        assert_eq!(low_battery(15, 14, false, false), (true, true));
        assert_eq!(low_battery(0, 5, false, false), (false, false), "off");
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_pipeline(
    fp: Fingerprint,
    name: String,
    cfg: AudioConfig,
    mode: LatencyMode,
    mut audio: mpsc::Receiver<(AudioPacket, u64)>,
    volume: f32,
    sound: crate::dsp::SoundSettings,
    state: Arc<Mutex<HubState>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> PipelineHandle {
    let vol = Arc::new(AtomicU32::new(volume.to_bits()));
    let stop = Arc::new(AtomicBool::new(false));
    let (marker_tx, marker_rx) = std::sync::mpsc::channel::<u64>();
    let sound = Arc::new(Mutex::new(sound));
    let recording = Arc::new(AtomicBool::new(false));
    let rec_flag = recording.clone();
    let handle = PipelineHandle { conn: 0, volume: vol.clone(), sound: sound.clone(), recording, markers: marker_tx, stop: stop.clone() };
    std::thread::Builder::new()
        .name(format!("phone-{}", &fp.to_hex()[..8]))
        .spawn(move || {
            let stream_name = format!("Phone audio — {name}");
            let node_name = format!("headsetbridge.{}", &fp.to_hex()[..8]);
            let first = sound.lock().unwrap().clone();
            let mut output = first.output.clone();
            let mut player = match PwPlayer::new_on(&stream_name, &node_name, &cfg, "Music", &output) {
                Ok(p) => p,
                Err(e) => return eprintln!("PipeWire: {e}"),
            };
            let mut dsp = crate::dsp::Processor::new(cfg.sample_rate, cfg.channels as usize, first);
            let mut wav: Option<crate::record::WavWriter> = None;
            let (min_t, max_t) = jitter_bounds(mode);
            let mut jb = JitterBuffer::new(cfg.frame_ms, min_t, max_t);
            let mut dec = match OpusDecoder::new(&cfg) {
                Ok(d) => d,
                Err(e) => return eprintln!("decoder: {e}"),
            };
            let mut drift = DriftCorrector::new(cfg.sample_rate, cfg.channels, cfg.samples_per_frame());
            let frame_len = cfg.samples_per_frame() * cfg.channels as usize;
            let silence = vec![0i16; frame_len];
            // Arrival times from hb-core use their own clock; only differences matter to
            // the jitter buffer, so we timestamp pops on ours.
            let start = Instant::now();
            let mut avg_depth: Option<f32> = None;
            let mut pending_marker: Option<u64> = None;
            let mut last_ui = Instant::now();
            let mut core_to_local: Option<i64> = None;

            let mut peak = 0f32;
            let mut last_meter = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                let mut got_packet = false;
                loop {
                    match audio.try_recv() {
                        Ok((pkt, arrival)) => {
                            got_packet = true;
                            let local = mono_us(start) as i64;
                            core_to_local.get_or_insert(local - arrival as i64);
                            jb.push(pkt, arrival);
                        }
                        Err(mpsc::error::TryRecvError::Empty) => break,
                        Err(mpsc::error::TryRecvError::Disconnected) => return,
                    }
                }
                if let Ok(m) = marker_rx.try_recv() {
                    pending_marker = Some(m);
                }
                if let Ok(want) = sound.try_lock().map(|s| s.clone()) {
                    if want.output != output {
                        // Another output device: reopen the stream there.
                        match PwPlayer::new_on(&stream_name, &node_name, &cfg, "Music", &want.output) {
                            Ok(p) => player = p,
                            Err(e) => eprintln!("output {}: {e}", want.output),
                        }
                        output = want.output.clone();
                    }
                    dsp.set(want);
                }
                player.set_volume(f32::from_bits(vol.load(Ordering::Relaxed)));

                while player.fill_ms() < RING_TARGET_MS {
                    let now = mono_us(start);
                    let pcm = match jb.pop(now) {
                        Pop::Frame(b) => dec.decode(Some(&b)).or_else(|_| dec.decode(None)).unwrap_or_else(|_| silence.clone()),
                        Pop::Missing => dec.decode(None).unwrap_or_else(|_| silence.clone()),
                        Pop::Underrun => {
                            avg_depth = None;
                            player.write(&silence);
                            continue;
                        }
                    };
                    let depth = jb.depth_ms() as f32;
                    let avg = avg_depth.get_or_insert(depth);
                    *avg += (depth - *avg) / 100.0;
                    // Detect the click before resampling: the resampler's delay can push it into the next frame.
                    if let (Some(marker_arrival), Some(offset)) = (pending_marker, core_to_local)
                        && let Some(i) = pcm.iter().position(|s| s.abs() > CLICK_THRESHOLD)
                    {
                        // Time the click leaves the speaker: queued ring + this frame offset + PW delay.
                        let ahead_ms = player.fill_ms() + (i / 2) as f32 * 1000.0 / cfg.sample_rate as f32 + player.output_delay_us() as f32 / 1000.0;
                        let marker_local = marker_arrival as i64 + offset;
                        let latency = (now as i64 - marker_local) as f32 / 1000.0 + ahead_ms;
                        eprintln!("latency: {latency:.1} ms (click played on phone → heard in headset)");
                        if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                            v.last_latency_ms = Some(latency);
                        }
                        pending_marker = None;
                        repaint();
                    }
                    let mut out = drift.process(&pcm, *avg, jb.target_ms() as f32);
                    dsp.process(&mut out);
                    match (rec_flag.load(Ordering::Relaxed), wav.is_some()) {
                        (true, false) => match crate::record::WavWriter::create(&crate::record::new_path(&name), cfg.sample_rate, cfg.channels as u16) {
                            Ok(w) => wav = Some(w),
                            Err(e) => {
                                eprintln!("recording: {e}");
                                rec_flag.store(false, Ordering::Relaxed);
                            }
                        },
                        (false, true) => finish_recording(wav.take(), &state, fp),
                        _ => {}
                    }
                    if let Some(w) = wav.as_mut() {
                        let _ = w.write(&out);
                    }
                    let gain = f32::from_bits(vol.load(Ordering::Relaxed));
                    let p = out.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0 * gain;
                    peak = peak.max(p.min(1.0));
                    player.write(&out);
                }

                if got_packet || last_meter.elapsed() > Duration::from_millis(33) {
                    let mut st = state.lock().unwrap();
                    if let Some(v) = st.phones.get_mut(&fp) {
                        if got_packet {
                            v.last_packet = Some(Instant::now());
                        }
                        if last_meter.elapsed() > Duration::from_millis(33) {
                            v.level = peak;
                            peak = 0.0;
                            last_meter = Instant::now();
                            drop(st);
                            repaint();
                        }
                    }
                }

                if last_ui.elapsed() > Duration::from_millis(250) {
                    last_ui = Instant::now();
                    if let Some(v) = state.lock().unwrap().phones.get_mut(&fp) {
                        v.buffer_ms = jb.depth_ms() + player.fill_ms() as u32;
                    }
                    repaint();
                }
                std::thread::sleep(TICK);
            }
        })
        .expect("spawn pipeline thread");
    handle
}

#[cfg(test)]
mod tests {

    #[test]
    fn phone_stays_online_while_another_connection_lives() {
        let fp = hb_core::identity::Fingerprint::of(b"phone");
        let mut online: HashMap<Fingerprint, std::collections::HashSet<u64>> = HashMap::new();
        online.entry(fp).or_default().insert(1); // broadcast extension
        online.entry(fp).or_default().insert(2); // the app
        assert!(!still_online_after(&mut online, fp, 2), "the app leaving must not end the stream");
        assert!(!still_online_after(&mut online, fp, 2), "a repeated offline is ignored");
        assert!(still_online_after(&mut online, fp, 1));
    }

    use super::*;

    fn fp(b: u8) -> Fingerprint {
        Fingerprint([b; 32])
    }

    #[test]
    fn first_request_starts_capture_and_stream() {
        let mut t = HashSet::new();
        assert_eq!(share_steps(&mut t, false, fp(1), true), vec![ShareStep::StartCapture, ShareStep::SendStart]);
        assert!(t.contains(&fp(1)));
    }

    #[test]
    fn re_request_after_reconnect_resends_start() {
        let mut t = HashSet::from([fp(1)]);
        assert_eq!(share_steps(&mut t, true, fp(1), true), vec![ShareStep::SendStart], "the new connection needs PcStreamStart");
    }

    #[test]
    fn last_listener_leaving_stops_capture() {
        let mut t = HashSet::from([fp(1), fp(2)]);
        assert_eq!(share_steps(&mut t, true, fp(1), false), vec![ShareStep::SendStop]);
        assert_eq!(share_steps(&mut t, true, fp(2), false), vec![ShareStep::SendStop, ShareStep::StopCapture]);
        assert_eq!(share_steps(&mut t, false, fp(3), false), vec![], "stopping a non-listener does nothing");
    }
}
