//! Runs the ReceiverServer and one audio pipeline thread per streaming phone.

use crate::drift::DriftCorrector;
use crate::player::PwPlayer;
use crate::settings::Settings;
use hb_core::audio::{AudioConfig, JitterBuffer, LatencyMode, OpusDecoder, Pop};
use hb_core::identity::{DeviceIdentity, Fingerprint};
use hb_core::proto::AudioPacket;
use hb_core::session::{ReceiverEvent, ReceiverServer};
use hb_core::trust::TrustStore;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How much decoded audio we keep queued for PipeWire.
const RING_TARGET_MS: f32 = 15.0;
const TICK: Duration = Duration::from_millis(2);
const CLICK_THRESHOLD: i16 = 16384;

pub fn jitter_bounds(mode: LatencyMode) -> (u32, u32) {
    match mode {
        LatencyMode::Low => (10, 30),
        LatencyMode::Balanced => (20, 60),
        LatencyMode::Stable => (60, 200),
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
    pub buffer_ms: u32,
    pub last_latency_ms: Option<f32>,
}

/// State the UI reads.
#[derive(Default)]
pub struct HubState {
    pub port: u16,
    pub pairing: Vec<PairingPrompt>,
    pub phones: HashMap<Fingerprint, PhoneView>,
    pub error: Option<String>,
}

pub enum HubCmd {
    Approve(Fingerprint, String),
    Reject(Fingerprint),
    SetVolume(Fingerprint, f32),
    SetLatencyMode(LatencyMode),
}

struct PipelineHandle {
    conn: u64,
    volume: Arc<AtomicU32>,
    markers: std::sync::mpsc::Sender<u64>,
    stop: Arc<AtomicBool>,
}

pub struct Hub {
    pub state: Arc<Mutex<HubState>>,
    pub cmds: mpsc::UnboundedSender<HubCmd>,
}

impl Hub {
    /// Starts the server on the current tokio runtime. `repaint` is called on every change.
    pub fn start(settings: Settings, auto_approve: bool, repaint: Arc<dyn Fn() + Send + Sync>) -> Hub {
        let state = Arc::new(Mutex::new(HubState::default()));
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(run(state.clone(), rx, settings, auto_approve, repaint));
        Hub { state, cmds: tx }
    }
}

fn pc_name() -> String {
    std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "Linux PC".into())
}

async fn run(
    state: Arc<Mutex<HubState>>,
    mut cmds: mpsc::UnboundedReceiver<HubCmd>,
    mut settings: Settings,
    auto_approve: bool,
    repaint: Arc<dyn Fn() + Send + Sync>,
) {
    let dir = crate::settings::config_dir();
    let id = match DeviceIdentity::load_or_create(&dir, &pc_name()) {
        Ok(id) => id,
        Err(e) => return fail(&state, &repaint, format!("identity: {e}")),
    };
    let trust = match TrustStore::load(&dir.join("trusted.json")) {
        Ok(t) => Arc::new(RwLock::new(t)),
        Err(e) => return fail(&state, &repaint, format!("trusted devices: {e}")),
    };
    let mut server = match ReceiverServer::bind(settings.port, id, trust, pc_name()).await {
        Ok(s) => s,
        Err(e) => return fail(&state, &repaint, format!("cannot listen on UDP {}: {e}", settings.port)),
    };
    let mut events = server.take_events().expect("events");
    state.lock().unwrap().port = server.local_port();
    repaint();
    let mut pipelines: HashMap<Fingerprint, PipelineHandle> = HashMap::new();
    let settings_path = dir.join("settings.json");

    loop {
        tokio::select! {
            ev = events.recv() => {
                let Some(ev) = ev else { break };
                match ev {
                    ReceiverEvent::PairingRequest { fp, name, code } => {
                        eprintln!("pairing request from {name}: code {code}");
                        if auto_approve {
                            server.approve(fp, name);
                        } else {
                            state.lock().unwrap().pairing.push(PairingPrompt { fp, name, code });
                        }
                    }
                    ReceiverEvent::PairingEnded { fp } => {
                        state.lock().unwrap().pairing.retain(|p| p.fp != fp);
                    }
                    ReceiverEvent::PhoneConnected { fp, conn, name, config, audio } => {
                        eprintln!("{name} streaming ({} ms frames)", config.frame_ms);
                        if let Some(old) = pipelines.remove(&fp) {
                            old.stop.store(true, Ordering::Relaxed);
                        }
                        let volume = *settings.volume_per_phone.get(&fp.to_hex()).unwrap_or(&1.0);
                        let mut handle = spawn_pipeline(fp, name.clone(), config, settings.latency_mode, audio, volume, state.clone(), repaint.clone());
                        handle.conn = conn;
                        pipelines.insert(fp, handle);
                        state.lock().unwrap().phones.insert(fp, PhoneView { name, streaming: true, volume, buffer_ms: 0, last_latency_ms: None });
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
                        }
                    }
                    ReceiverEvent::Marker { fp, arrival_us, .. } => {
                        if let Some(p) = pipelines.get(&fp) {
                            let _ = p.markers.send(arrival_us);
                        }
                    }
                }
                repaint();
            }
            cmd = cmds.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    HubCmd::Approve(fp, name) => {
                        server.approve(fp, name);
                        state.lock().unwrap().pairing.retain(|p| p.fp != fp);
                    }
                    HubCmd::Reject(fp) => {
                        server.reject(fp);
                        state.lock().unwrap().pairing.retain(|p| p.fp != fp);
                    }
                    HubCmd::SetVolume(fp, v) => {
                        if let Some(p) = pipelines.get(&fp) {
                            p.volume.store(v.to_bits(), Ordering::Relaxed);
                        }
                        if let Some(view) = state.lock().unwrap().phones.get_mut(&fp) {
                            view.volume = v;
                        }
                        settings.volume_per_phone.insert(fp.to_hex(), v);
                        let _ = settings.save(&settings_path);
                    }
                    HubCmd::SetLatencyMode(m) => {
                        settings.latency_mode = m;
                        let _ = settings.save(&settings_path);
                    }
                }
                repaint();
            }
        }
    }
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
fn spawn_pipeline(
    fp: Fingerprint,
    name: String,
    cfg: AudioConfig,
    mode: LatencyMode,
    mut audio: mpsc::Receiver<(AudioPacket, u64)>,
    volume: f32,
    state: Arc<Mutex<HubState>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> PipelineHandle {
    let vol = Arc::new(AtomicU32::new(volume.to_bits()));
    let stop = Arc::new(AtomicBool::new(false));
    let (marker_tx, marker_rx) = std::sync::mpsc::channel::<u64>();
    let handle = PipelineHandle { conn: 0, volume: vol.clone(), markers: marker_tx, stop: stop.clone() };
    std::thread::Builder::new()
        .name(format!("phone-{}", &fp.to_hex()[..8]))
        .spawn(move || {
            let stream_name = format!("Phone audio — {name}");
            let node_name = format!("headsetbridge.{}", &fp.to_hex()[..8]);
            let mut player = match PwPlayer::new(&stream_name, &node_name, &cfg) {
                Ok(p) => p,
                Err(e) => return eprintln!("PipeWire: {e}"),
            };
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

            while !stop.load(Ordering::Relaxed) {
                loop {
                    match audio.try_recv() {
                        Ok((pkt, arrival)) => {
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
                    if let (Some(marker_arrival), Some(offset)) = (pending_marker, core_to_local) {
                        if let Some(i) = pcm.iter().position(|s| s.abs() > CLICK_THRESHOLD) {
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
                    }
                    let out = drift.process(&pcm, *avg, jb.target_ms() as f32);
                    player.write(&out);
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
