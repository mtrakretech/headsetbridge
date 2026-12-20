//! PC side: accept phones, run pairing approval, deliver audio packets and control events.

use super::{CLOSE_PAIRING_ENDED, CLOSE_PROTOCOL, CLOSE_REJECTED, CLOSE_SHUTDOWN, mono_us};
use crate::audio::AudioConfig;
use crate::identity::{DeviceIdentity, Fingerprint, pairing_code};
use crate::proto::{AudioPacket, ControlMsg, FEATURES, MediaCmd, PROTOCOL_VERSION, read_control, read_frame_ext, write_frame, write_frame_ext};
use crate::transport::{peer_fingerprint, server_config};
use crate::trust::TrustStore;
use bytes::Bytes;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Long enough to walk to the PC and click Approve.
const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_PENDING_PAIRINGS: usize = 4;
const AUDIO_QUEUE: usize = 512;
static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

/// One pending pairing: the decision channel plus an id so a replaced attempt can tell it lost.
struct Pending {
    attempt: u64,
    decide: oneshot::Sender<bool>,
}

#[derive(Debug)]
pub enum ReceiverEvent {
    /// An unknown phone wants to pair; show `code` and call `approve` or `reject`.
    PairingRequest {
        fp: Fingerprint,
        name: String,
        code: String,
    },
    /// The pairing request for `fp` is over (phone left, timed out, or replaced): drop its prompt.
    PairingEnded {
        fp: Fingerprint,
    },
    /// A paired phone connected (whether or not it streams). `conn` matches `PhoneOffline`.
    /// A file transfer message from the phone (see `files`).
    File {
        fp: Fingerprint,
        msg: ControlMsg,
    },
    /// The phone's answer to `SendSms` (`error` empty when sent).
    SmsResult {
        fp: Fingerprint,
        id: u64,
        error: String,
    },
    /// The phone copied text (clipboard sync).
    Clipboard {
        fp: Fingerprint,
        text: String,
    },
    /// What can be done with a phone notification from the PC (reply).
    NotifyActions {
        fp: Fingerprint,
        id: String,
        can_reply: bool,
    },
    PhoneOnline {
        fp: Fingerprint,
        conn: u64,
        name: String,
        /// The phone app's feature level (`proto::FEATURES`; 0 = older app).
        features: u32,
    },
    /// Connection `conn` of phone `fp` closed.
    PhoneOffline {
        fp: Fingerprint,
        conn: u64,
    },
    /// A paired phone started streaming. Packets arrive with their arrival time (µs).
    /// `conn` identifies this stream; the matching `PhoneDisconnected` carries the same value.
    PhoneConnected {
        fp: Fingerprint,
        conn: u64,
        name: String,
        config: AudioConfig,
        audio: mpsc::Receiver<(AudioPacket, u64)>,
    },
    /// The stream `conn` of phone `fp` stopped or its connection closed.
    PhoneDisconnected {
        fp: Fingerprint,
        conn: u64,
    },
    Marker {
        fp: Fingerprint,
        capture_ts_us: u64,
        arrival_us: u64,
    },
    /// The phone changed its playback volume on this PC (0.0–4.0).
    RemoteVolume {
        fp: Fingerprint,
        volume: f32,
    },
    /// The phone muted or unmuted itself on this PC.
    RemoteMute {
        fp: Fingerprint,
        muted: bool,
    },
    /// A phone notification (or incoming call when `call`).
    Notify {
        fp: Fingerprint,
        id: String,
        app: String,
        title: String,
        text: String,
        call: bool,
    },
    NotifyRemoved {
        fp: Fingerprint,
        id: String,
    },
    /// What the phone's media player is showing.
    NowPlaying {
        fp: Fingerprint,
        app: String,
        title: String,
        artist: String,
        playing: bool,
    },
    /// The phone pressed a media button for the PC's player.
    MediaCommand {
        fp: Fingerprint,
        cmd: MediaCmd,
    },
    Battery {
        fp: Fingerprint,
        percent: u8,
        charging: bool,
    },
    /// The phone wants (or no longer wants) the PC's sound.
    RequestPcAudio {
        fp: Fingerprint,
        on: bool,
    },
    SeekTo {
        fp: Fingerprint,
        position_ms: u64,
    },
    /// Always within 0.0..=1.0.
    SetPcVolume {
        fp: Fingerprint,
        level: f32,
    },
    /// The phone's "pause the PC while I play" choice.
    PausePcMedia {
        fp: Fingerprint,
        on: bool,
    },
}

struct Inner {
    id: DeviceIdentity,
    /// This PC's name, sent to phones in `Welcome`. Changeable while running (rename).
    name: RwLock<String>,
    trust: Arc<RwLock<TrustStore>>,
    pending: Mutex<HashMap<Fingerprint, Pending>>,
    events: mpsc::Sender<ReceiverEvent>,
    /// Outgoing control messages per live connection: id → (phone, queue).
    outbox: Mutex<HashMap<u64, Outlet>>,
}

/// Ways to reach one live connection.
struct Outlet {
    fp: Fingerprint,
    /// The phone's feature level: messages it wouldn't understand are not sent.
    features: u32,
    ctrl: mpsc::UnboundedSender<ControlMsg>,
    conn: quinn::Connection,
}

/// Sends control messages to a connected phone; cheap to clone.
#[derive(Clone)]
pub struct ControlHandle(Arc<Inner>);

impl ControlHandle {
    /// Queues `m` for `fp`; false if the phone has no live connection that understands it.
    pub fn send_to(&self, fp: Fingerprint, m: ControlMsg) -> bool {
        let mut sent = false;
        for o in self.0.outbox.lock().unwrap().values() {
            if o.fp == fp && o.features >= m.needs() {
                sent |= o.ctrl.send(m.clone()).is_ok();
            }
        }
        sent
    }
}

pub struct ReceiverServer {
    endpoint: quinn::Endpoint,
    inner: Arc<Inner>,
    events: Option<mpsc::Receiver<ReceiverEvent>>,
}

impl ReceiverServer {
    /// Listens on UDP `port` (0 = any) on all IPv4 interfaces.
    pub async fn bind(port: u16, id: DeviceIdentity, trust: Arc<RwLock<TrustStore>>, name: String) -> std::io::Result<Self> {
        // TLS accepts any client certificate; trust is enforced after `Hello` so unknown
        // phones can be shown to the user for approval.
        let cfg = server_config(&id, Arc::new(|_: &Fingerprint| true));
        // Both IPv6 and IPv4 (a dual-stack socket), so phones that resolve the PC's name to
        // an IPv6 address connect too; plain IPv4 if this system has no IPv6.
        let endpoint = match dual_stack(port).and_then(|sock| quinn::Endpoint::new(Default::default(), Some(cfg.clone()), sock, Arc::new(quinn::TokioRuntime)))
        {
            Ok(ep) => ep,
            Err(_) => quinn::Endpoint::server(cfg, SocketAddr::from(([0, 0, 0, 0], port)))?,
        };
        let (tx, rx) = mpsc::channel(64);
        let inner = Arc::new(Inner { id, name: RwLock::new(name), trust, pending: Mutex::new(HashMap::new()), events: tx, outbox: Mutex::new(HashMap::new()) });
        let ep = endpoint.clone();
        let accept_inner = inner.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                tokio::spawn(handle(accept_inner.clone(), incoming));
            }
        });
        Ok(Self { endpoint, inner, events: Some(rx) })
    }

    /// Renames this PC for phones that connect from now on.
    pub fn set_name(&self, name: String) {
        *self.inner.name.write().unwrap() = name;
    }

    /// The event stream; can be taken once.
    pub fn take_events(&mut self) -> Option<mpsc::Receiver<ReceiverEvent>> {
        self.events.take()
    }

    pub fn local_port(&self) -> u16 {
        self.endpoint.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Trusts the phone (persisted) and lets its pending connection continue. Does nothing
    /// if that phone is no longer waiting: a stale prompt must not grant trust.
    pub fn approve(&self, fp: Fingerprint, name: String) {
        let Some(p) = self.inner.pending.lock().unwrap().remove(&fp) else { return };
        {
            let mut t = self.inner.trust.write().unwrap();
            t.add(fp, name);
            if let Err(e) = t.save() {
                log_err("saving trust store", &e);
            }
        }
        let _ = p.decide.send(true);
    }

    /// Sends a control message to every connected phone.
    pub fn broadcast(&self, m: ControlMsg) {
        for o in self.inner.outbox.lock().unwrap().values() {
            if o.features >= m.needs() {
                let _ = o.ctrl.send(m.clone());
            }
        }
    }

    /// A handle that sends control messages to phones from another task (file transfers).
    pub fn control_handle(&self) -> ControlHandle {
        ControlHandle(self.inner.clone())
    }

    /// Sends a control message to every connection of one phone.
    pub fn send_to(&self, fp: Fingerprint, m: ControlMsg) {
        for o in self.inner.outbox.lock().unwrap().values() {
            if o.fp == fp && o.features >= m.needs() {
                let _ = o.ctrl.send(m.clone());
            }
        }
    }

    /// Sends one audio datagram to every connection of one phone (PC → phone audio).
    /// Never blocks; QUIC drops the oldest queued datagram when its buffer is full.
    pub fn send_datagram(&self, fp: Fingerprint, pkt: Bytes) {
        for o in self.inner.outbox.lock().unwrap().values() {
            if o.fp == fp {
                let _ = o.conn.send_datagram(pkt.clone());
            }
        }
    }

    /// Ends every live connection of `fp` as rejected (after "Forget"): the phone stops
    /// streaming at once and does not reconnect by itself.
    pub fn disconnect(&self, fp: Fingerprint) {
        for o in self.inner.outbox.lock().unwrap().values() {
            if o.fp == fp {
                close(&o.conn, CLOSE_REJECTED, b"forgotten");
            }
        }
    }

    pub fn reject(&self, fp: Fingerprint) {
        if let Some(p) = self.inner.pending.lock().unwrap().remove(&fp) {
            let _ = p.decide.send(false);
        }
    }
}

impl Drop for ReceiverServer {
    fn drop(&mut self) {
        self.endpoint.close(quinn::VarInt::from_u32(CLOSE_SHUTDOWN), b"shutdown");
    }
}

fn dual_stack(port: u16) -> std::io::Result<std::net::UdpSocket> {
    let s = socket2::Socket::new(socket2::Domain::IPV6, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    s.set_only_v6(false)?;
    s.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)).into())?;
    Ok(s.into())
}

fn log_err(what: &str, e: &dyn std::fmt::Display) {
    eprintln!("hb-core receiver: {what}: {e}");
}

fn close(conn: &quinn::Connection, code: u32, reason: &[u8]) {
    conn.close(quinn::VarInt::from_u32(code), reason);
}

async fn handle(inner: Arc<Inner>, incoming: quinn::Incoming) {
    let Ok(conn) = incoming.await else { return };
    let Some(fp) = peer_fingerprint(&conn) else { return close(&conn, CLOSE_PROTOCOL, b"no certificate") };
    let Ok(Ok((mut send, mut recv))) = tokio::time::timeout(HELLO_TIMEOUT, conn.accept_bi()).await else {
        return close(&conn, CLOSE_PROTOCOL, b"no control stream");
    };
    let (name, features) = match tokio::time::timeout(HELLO_TIMEOUT, read_frame_ext::<_, ControlMsg>(&mut recv)).await {
        Ok(Ok((ControlMsg::Hello { protocol, device_name, .. }, features))) if protocol == PROTOCOL_VERSION => (device_name, features),
        _ => return close(&conn, CLOSE_PROTOCOL, b"bad hello"),
    };

    let trusted = inner.trust.read().unwrap().contains(&fp);
    if !trusted {
        match await_approval(&inner, &conn, fp, &name).await {
            Approval::Approved => {}
            Approval::Rejected => return close(&conn, CLOSE_REJECTED, b"rejected"),
            Approval::Ended => return close(&conn, CLOSE_PAIRING_ENDED, b"pairing ended"),
        }
    }
    let welcome_name = inner.name.read().unwrap().clone();
    if write_frame_ext(&mut send, &ControlMsg::Welcome { device_name: welcome_name }, FEATURES).await.is_err() {
        return;
    }

    // Control reads run in their own task: `read_frame` is not cancel-safe inside select!.
    let (ctrl_tx, mut ctrl_rx) = mpsc::channel::<ControlMsg>(16);
    tokio::spawn(async move {
        while let Ok(m) = read_control(&mut recv).await {
            if ctrl_tx.send(m).await.is_err() {
                break;
            }
        }
    });

    let mut audio_tx: Option<mpsc::Sender<(AudioPacket, u64)>> = None;
    let mut stream_id = 0u64;
    let conn_id = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ControlMsg>();
    inner.outbox.lock().unwrap().insert(conn_id, Outlet { fp, features, ctrl: out_tx, conn: conn.clone() });
    let _ = inner.events.send(ReceiverEvent::PhoneOnline { fp, conn: conn_id, name: name.clone(), features }).await;
    loop {
        tokio::select! {
            m = ctrl_rx.recv() => match m {
                Some(ControlMsg::StreamStart { config }) => {
                    let (tx, rx) = mpsc::channel(AUDIO_QUEUE);
                    audio_tx = Some(tx);
                    stream_id = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
                    let _ = inner.events.send(ReceiverEvent::PhoneConnected { fp, conn: stream_id, name: name.clone(), config, audio: rx }).await;
                }
                Some(ControlMsg::StreamStop) => {
                    if audio_tx.take().is_some() {
                        let _ = inner.events.send(ReceiverEvent::PhoneDisconnected { fp, conn: stream_id }).await;
                    }
                }
                Some(ControlMsg::LatencyMarker { capture_ts_us }) => {
                    let _ = inner.events.send(ReceiverEvent::Marker { fp, capture_ts_us, arrival_us: mono_us() }).await;
                }
                Some(ControlMsg::Ping { t_us }) => {
                    let _ = write_frame(&mut send, &ControlMsg::Pong { t_us }).await;
                }
                Some(ControlMsg::RemoteVolume { volume }) => {
                    let volume = crate::audio::Limiter::clamp_volume(volume);
                    let _ = inner.events.send(ReceiverEvent::RemoteVolume { fp, volume }).await;
                }
                Some(ControlMsg::RemoteMute { muted }) => {
                    let _ = inner.events.send(ReceiverEvent::RemoteMute { fp, muted }).await;
                }
                Some(ControlMsg::Notify { id, app, title, text, call }) => {
                    let _ = inner.events.send(ReceiverEvent::Notify { fp, id, app, title, text, call }).await;
                }
                Some(m @ (ControlMsg::FileOffer { .. } | ControlMsg::FileChunk { .. } | ControlMsg::FileDone { .. } | ControlMsg::FileCancel { .. })) => {
                    let _ = inner.events.send(ReceiverEvent::File { fp, msg: m }).await;
                }
                Some(ControlMsg::SmsResult { id, error }) => {
                    let _ = inner.events.send(ReceiverEvent::SmsResult { fp, id, error }).await;
                }
                Some(ControlMsg::Clipboard { text }) => {
                    let _ = inner.events.send(ReceiverEvent::Clipboard { fp, text }).await;
                }
                Some(ControlMsg::NotifyActions { id, can_reply }) => {
                    let _ = inner.events.send(ReceiverEvent::NotifyActions { fp, id, can_reply }).await;
                }
                Some(ControlMsg::NotifyRemoved { id }) => {
                    let _ = inner.events.send(ReceiverEvent::NotifyRemoved { fp, id }).await;
                }
                Some(ControlMsg::NowPlaying { app, title, artist, playing }) => {
                    let _ = inner.events.send(ReceiverEvent::NowPlaying { fp, app, title, artist, playing }).await;
                }
                Some(ControlMsg::MediaCommand { cmd }) => {
                    let _ = inner.events.send(ReceiverEvent::MediaCommand { fp, cmd }).await;
                }
                Some(ControlMsg::Battery { percent, charging }) => {
                    let _ = inner.events.send(ReceiverEvent::Battery { fp, percent: percent.min(100), charging }).await;
                }
                Some(ControlMsg::RequestPcAudio { on }) => {
                    let _ = inner.events.send(ReceiverEvent::RequestPcAudio { fp, on }).await;
                }
                Some(ControlMsg::PausePcMedia { on }) => {
                    let _ = inner.events.send(ReceiverEvent::PausePcMedia { fp, on }).await;
                }
                Some(ControlMsg::SeekTo { position_ms }) => {
                    let _ = inner.events.send(ReceiverEvent::SeekTo { fp, position_ms }).await;
                }
                Some(ControlMsg::SetPcVolume { level }) => {
                    let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
                    let _ = inner.events.send(ReceiverEvent::SetPcVolume { fp, level }).await;
                }
                Some(_) => {}
                None => break,
            },
            Some(m) = out_rx.recv() => {
                if write_frame(&mut send, &m).await.is_err() {
                    break;
                }
            }
            d = conn.read_datagram() => match d {
                Ok(bytes) => {
                    if let (Some(tx), Ok(pkt)) = (audio_tx.as_ref(), AudioPacket::decode(&bytes)) {
                        // Full queue means the consumer is stalled: dropping is better than blocking.
                        let _ = tx.try_send((pkt, mono_us()));
                    }
                }
                Err(_) => break,
            },
        }
    }
    inner.outbox.lock().unwrap().remove(&conn_id);
    if audio_tx.is_some() {
        let _ = inner.events.send(ReceiverEvent::PhoneDisconnected { fp, conn: stream_id }).await;
    }
    let _ = inner.events.send(ReceiverEvent::PhoneOffline { fp, conn: conn_id }).await;
}

enum Approval {
    Approved,
    Rejected,
    /// The phone left, the request timed out, or a newer attempt from the same phone replaced it.
    Ended,
}

/// Emits a pairing request and waits for the user's decision, the phone leaving, or 30 s.
/// A retry from the same phone replaces the older request instead of being refused.
async fn await_approval(inner: &Arc<Inner>, conn: &quinn::Connection, fp: Fingerprint, name: &str) -> Approval {
    let attempt = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
    let rx = {
        let mut pending = inner.pending.lock().unwrap();
        if pending.len() >= MAX_PENDING_PAIRINGS && !pending.contains_key(&fp) {
            return Approval::Ended;
        }
        let (tx, rx) = oneshot::channel();
        // Dropping the old sender ends the older attempt (its rx errors out).
        pending.insert(fp, Pending { attempt, decide: tx });
        rx
    };
    let code = pairing_code(&inner.id.fingerprint(), &fp);
    let _ = inner.events.send(ReceiverEvent::PairingRequest { fp, name: name.to_string(), code }).await;
    let outcome = tokio::select! {
        r = tokio::time::timeout(PAIRING_TIMEOUT, rx) => match r {
            Ok(Ok(true)) => Approval::Approved,
            Ok(Ok(false)) => Approval::Rejected,
            _ => Approval::Ended,
        },
        _ = conn.closed() => Approval::Ended,
    };
    if matches!(outcome, Approval::Ended) {
        let mine = {
            let mut pending = inner.pending.lock().unwrap();
            let mine = pending.get(&fp).is_some_and(|p| p.attempt == attempt);
            if mine {
                pending.remove(&fp);
            }
            mine
        };
        if mine {
            let _ = inner.events.send(ReceiverEvent::PairingEnded { fp }).await;
        }
    }
    outcome
}
