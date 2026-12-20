//! Phone side: connect to a PC, pair, and stream Opus frames as QUIC datagrams.

use super::{CLOSE_REJECTED, CLOSE_SHUTDOWN, mono_us};
use crate::audio::{AudioConfig, CodecError, OpusEncoder, Playback, SilenceGate};
use crate::identity::{DeviceIdentity, Fingerprint, pairing_code};
use crate::proto::{AudioPacket, ControlMsg, DeviceKind, FEATURES, PROTOCOL_VERSION, ProtoError, read_control, read_frame_ext, write_frame, write_frame_ext};
use crate::transport::{client_config, peer_fingerprint};
use bytes::Bytes;
use std::collections::HashMap;
use std::mem::Discriminant;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const SILENCE_HOLD_MS: u32 = 1000;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("connect: {0}")]
    Connect(#[from] quinn::ConnectError),
    #[error("connection: {0}")]
    Connection(#[from] quinn::ConnectionError),
    #[error("protocol: {0}")]
    Proto(#[from] ProtoError),
    #[error("codec: {0}")]
    Codec(#[from] CodecError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("the PC rejected pairing")]
    Rejected,
    #[error("stream not started")]
    NotStarted,
    #[error("timed out")]
    Timeout,
    #[error("unexpected: {0}")]
    Unexpected(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConnState {
    Connecting,
    /// Waiting for the user to approve this phone on the PC; both screens show `code`.
    AwaitingApproval {
        code: String,
    },
    Connected {
        rtt_ms: f32,
    },
    Disconnected,
    /// The PC refused pairing; the supervisor stops retrying.
    Rejected,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SenderStats {
    pub rtt_ms: f32,
    pub frames_sent: u64,
    pub frames_gated: u64,
    pub bytes_sent: u64,
}

#[derive(Default)]
struct Counters {
    frames_sent: AtomicU64,
    frames_gated: AtomicU64,
    bytes_sent: AtomicU64,
}

fn client_endpoint(addr: SocketAddr) -> std::io::Result<quinn::Endpoint> {
    let bind: SocketAddr = if addr.is_ipv6() { "[::]:0".parse().unwrap() } else { "0.0.0.0:0".parse().unwrap() };
    quinn::Endpoint::client(bind)
}

fn map_closed(e: SessionError, conn: &quinn::Connection) -> SessionError {
    match conn.close_reason() {
        Some(quinn::ConnectionError::ApplicationClosed(c)) if c.error_code == quinn::VarInt::from_u32(CLOSE_REJECTED) => SessionError::Rejected,
        _ => e,
    }
}

/// TLS done and `Hello` sent; waiting for the PC to welcome (or reject) this phone.
pub struct PendingSession {
    endpoint: quinn::Endpoint,
    conn: quinn::Connection,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    server_fp: Fingerprint,
    code: String,
}

impl PendingSession {
    pub fn server_fingerprint(&self) -> Fingerprint {
        self.server_fp
    }

    pub fn pairing_code(&self) -> String {
        self.code.clone()
    }

    /// Resolves once the PC accepts; `Err(Rejected)` if it refuses.
    pub async fn accepted(mut self) -> Result<SenderSession, SessionError> {
        let pc_features = match read_frame_ext::<_, ControlMsg>(&mut self.recv).await {
            Ok((ControlMsg::Welcome { .. }, f)) => f,
            Ok(other) => return Err(SessionError::Unexpected(format!("{other:?}"))),
            Err(e) => {
                let _ = self.conn.closed().await;
                return Err(map_closed(e.into(), &self.conn));
            }
        };
        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<ControlMsg>();
        let mut send = self.send;
        tokio::spawn(async move {
            while let Some(m) = ctrl_rx.recv().await {
                // An older PC would drop the connection on a message it can't read.
                if m.needs() > pc_features {
                    continue;
                }
                if write_frame(&mut send, &m).await.is_err() {
                    break;
                }
            }
        });
        let mut recv = self.recv;
        let (pc_audio_tx, pc_audio) = watch::channel(false);
        let (inbox_tx, inbox) = mpsc::unbounded_channel::<ControlMsg>();
        let playback: Arc<Mutex<Option<Playback>>> = Arc::new(Mutex::new(None));
        let pb = playback.clone();
        tokio::spawn(async move {
            while let Ok(m) = read_control(&mut recv).await {
                match &m {
                    ControlMsg::PcAudio { playing } => {
                        pc_audio_tx.send_replace(*playing);
                        continue;
                    }
                    ControlMsg::PcStreamStart { config } => *pb.lock().unwrap() = Playback::new(config).ok(),
                    ControlMsg::PcStreamStop => *pb.lock().unwrap() = None,
                    _ => {}
                }
                let _ = inbox_tx.send(m);
            }
        });
        // PC → phone audio: datagrams go straight into the playout buffer.
        let dconn = self.conn.clone();
        let pb = playback.clone();
        tokio::spawn(async move {
            while let Ok(d) = dconn.read_datagram().await {
                if let (Ok(pkt), Some(p)) = (AudioPacket::decode(&d), pb.lock().unwrap().as_mut()) {
                    p.push(pkt, mono_us());
                }
            }
        });
        Ok(SenderSession {
            _endpoint: self.endpoint,
            conn: self.conn,
            server_fp: self.server_fp,
            ctrl_tx,
            pc_audio,
            inbox: Some(inbox),
            playback,
            encoder: None,
            gate: SilenceGate::new(48000, SILENCE_HOLD_MS),
            seq: 0,
            counters: Arc::new(Counters::default()),
        })
    }
}

/// An accepted, live connection to one PC.
pub struct SenderSession {
    _endpoint: quinn::Endpoint,
    conn: quinn::Connection,
    server_fp: Fingerprint,
    ctrl_tx: mpsc::UnboundedSender<ControlMsg>,
    pc_audio: watch::Receiver<bool>,
    inbox: Option<mpsc::UnboundedReceiver<ControlMsg>>,
    playback: Arc<Mutex<Option<Playback>>>,
    encoder: Option<OpusEncoder>,
    gate: SilenceGate,
    seq: u32,
    counters: Arc<Counters>,
}

impl SenderSession {
    /// Connects and sends `Hello`. `server_fp = None` trusts on first use.
    pub async fn open(addr: SocketAddr, id: &DeviceIdentity, server_fp: Option<Fingerprint>, device_name: &str) -> Result<PendingSession, SessionError> {
        let endpoint = client_endpoint(addr)?;
        let connecting = endpoint.connect_with(client_config(id, server_fp), addr, "hb.local")?;
        let conn = tokio::time::timeout(CONNECT_TIMEOUT, connecting).await.map_err(|_| SessionError::Timeout)??;
        let server_fp = peer_fingerprint(&conn).ok_or_else(|| SessionError::Unexpected("no server certificate".into()))?;
        let (mut send, recv) = conn.open_bi().await?;
        let hello = ControlMsg::Hello { protocol: PROTOCOL_VERSION, device_name: device_name.to_string(), device_kind: DeviceKind::Phone };
        write_frame_ext(&mut send, &hello, FEATURES).await?;
        let code = pairing_code(&server_fp, &id.fingerprint());
        Ok(PendingSession { endpoint, conn, send, recv, server_fp, code })
    }

    /// `open` + `accepted` in one call.
    pub async fn connect(
        addr: SocketAddr,
        id: &DeviceIdentity,
        server_fp: Option<Fingerprint>,
        device_name: &str,
    ) -> Result<(SenderSession, Fingerprint), SessionError> {
        let s = Self::open(addr, id, server_fp, device_name).await?.accepted().await?;
        let fp = s.server_fp;
        Ok((s, fp))
    }

    fn ctrl(&self, m: ControlMsg) -> Result<(), SessionError> {
        self.ctrl_tx.send(m).map_err(|_| SessionError::Unexpected("control stream closed".into()))
    }

    /// Sends any control message to the PC (volume, mute…).
    pub fn send_control(&self, m: ControlMsg) -> Result<(), SessionError> {
        self.ctrl(m)
    }

    /// Whether the PC's own media is playing, as last reported by the PC.
    pub fn pc_audio(&self) -> watch::Receiver<bool> {
        self.pc_audio.clone()
    }

    /// Messages from the PC other than `PcAudio` (media buttons, PC stream start/stop…). Once.
    pub fn take_inbox(&mut self) -> Option<mpsc::UnboundedReceiver<ControlMsg>> {
        self.inbox.take()
    }

    /// Fills `out` with PC audio (interleaved PCM16). Silence when the PC is not sending.
    /// Returns true if any real audio was written.
    pub fn pull_pc_audio(&self, out: &mut [i16]) -> bool {
        match self.playback.lock().unwrap().as_mut() {
            Some(p) => p.pull(out, mono_us()),
            None => {
                out.fill(0);
                false
            }
        }
    }

    pub fn start(&mut self, cfg: AudioConfig) -> Result<(), SessionError> {
        self.encoder = Some(OpusEncoder::new(&cfg)?);
        self.gate = SilenceGate::new(cfg.sample_rate, SILENCE_HOLD_MS);
        self.ctrl(ControlMsg::StreamStart { config: cfg })
    }

    pub fn stop(&mut self) -> Result<(), SessionError> {
        self.encoder = None;
        self.ctrl(ControlMsg::StreamStop)
    }

    pub fn send_marker(&self, capture_ts_us: u64) -> Result<(), SessionError> {
        self.ctrl(ControlMsg::LatencyMarker { capture_ts_us })
    }

    pub fn is_streaming(&self) -> bool {
        self.encoder.is_some()
    }

    /// Silence-gates, encodes and sends one frame. Never blocks: QUIC drops the oldest
    /// queued datagram if the send buffer is full.
    pub fn push_pcm(&mut self, pcm: &[i16]) -> Result<(), SessionError> {
        let enc = self.encoder.as_mut().ok_or(SessionError::NotStarted)?;
        if !self.gate.should_send(pcm) {
            self.counters.frames_gated.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        let payload = enc.encode(pcm)?;
        let pkt = AudioPacket { seq: self.seq, capture_ts_us: mono_us(), payload: Bytes::from(payload) }.encode();
        self.seq = self.seq.wrapping_add(1);
        let len = pkt.len() as u64;
        self.conn.send_datagram(pkt).map_err(|e| SessionError::Unexpected(e.to_string()))?;
        self.counters.frames_sent.fetch_add(1, Ordering::Relaxed);
        self.counters.bytes_sent.fetch_add(len, Ordering::Relaxed);
        Ok(())
    }

    pub fn stats(&self) -> SenderStats {
        SenderStats {
            rtt_ms: self.conn.rtt().as_secs_f32() * 1000.0,
            frames_sent: self.counters.frames_sent.load(Ordering::Relaxed),
            frames_gated: self.counters.frames_gated.load(Ordering::Relaxed),
            bytes_sent: self.counters.bytes_sent.load(Ordering::Relaxed),
        }
    }

    pub fn server_fingerprint(&self) -> Fingerprint {
        self.server_fp
    }

    pub fn close(&self) {
        self.conn.close(quinn::VarInt::from_u32(CLOSE_SHUTDOWN), b"bye");
    }
}

struct Shared {
    session: Mutex<Option<SenderSession>>,
    stream_cfg: Mutex<Option<AudioConfig>>,
    server_fp: Mutex<Option<Fingerprint>>,
    state: watch::Sender<ConnState>,
    shutdown: watch::Sender<bool>,
    /// Latest message of each "state" kind (volume, mute, battery, PC-audio request…);
    /// all re-sent after every reconnect.
    sticky: Mutex<HashMap<Discriminant<ControlMsg>, ControlMsg>>,
    pc_audio: watch::Sender<bool>,
    inbox_tx: mpsc::UnboundedSender<ControlMsg>,
    inbox: Mutex<Option<mpsc::UnboundedReceiver<ControlMsg>>>,
}

/// Keeps a phone connected to one PC: reconnects with backoff (0.5 s → 5 s) and
/// restarts the stream after every reconnect, so capture never has to stop.
#[derive(Clone)]
pub struct SenderSupervisor {
    shared: Arc<Shared>,
}

impl SenderSupervisor {
    /// Starts the background connect loop. Must be called inside a tokio runtime.
    pub fn spawn(addr: SocketAddr, id: DeviceIdentity, server_fp: Option<Fingerprint>, device_name: String) -> SenderSupervisor {
        Self::spawn_to(Target::Addr(addr), id, server_fp, device_name)
    }

    /// Like `spawn`, but looks `host` up again before every attempt (the PC's address may
    /// change, or a `.local` name may resolve differently) and tries each address it gets,
    /// IPv4 first.
    pub fn spawn_host(host: String, port: u16, id: DeviceIdentity, server_fp: Option<Fingerprint>, device_name: String) -> SenderSupervisor {
        Self::spawn_to(Target::Host(host, port), id, server_fp, device_name)
    }

    fn spawn_to(target: Target, id: DeviceIdentity, server_fp: Option<Fingerprint>, device_name: String) -> SenderSupervisor {
        let (inbox_tx, inbox) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            session: Mutex::new(None),
            stream_cfg: Mutex::new(None),
            server_fp: Mutex::new(server_fp),
            state: watch::channel(ConnState::Connecting).0,
            shutdown: watch::channel(false).0,
            sticky: Mutex::new(HashMap::new()),
            pc_audio: watch::channel(false).0,
            inbox_tx,
            inbox: Mutex::new(Some(inbox)),
        });
        tokio::spawn(run(shared.clone(), target, id, device_name));
        SenderSupervisor { shared }
    }

    pub fn state(&self) -> ConnState {
        self.shared.state.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<ConnState> {
        self.shared.state.subscribe()
    }

    pub fn server_fingerprint(&self) -> Option<Fingerprint> {
        *self.shared.server_fp.lock().unwrap()
    }

    pub fn start_stream(&self, cfg: AudioConfig) {
        *self.shared.stream_cfg.lock().unwrap() = Some(cfg);
        if let Some(s) = self.shared.session.lock().unwrap().as_mut() {
            let _ = s.start(cfg);
        }
    }

    pub fn stop_stream(&self) {
        *self.shared.stream_cfg.lock().unwrap() = None;
        if let Some(s) = self.shared.session.lock().unwrap().as_mut() {
            let _ = s.stop();
        }
    }

    /// Forwards to the live session; discarded while disconnected or not streaming.
    pub fn push_pcm(&self, pcm: &[i16]) {
        if let Some(s) = self.shared.session.lock().unwrap().as_mut()
            && s.is_streaming()
        {
            let _ = s.push_pcm(pcm);
        }
    }

    /// Volume for this phone on the PC; remembered and re-sent after reconnects.
    pub fn set_remote_volume(&self, volume: f32) {
        self.send_sticky(ControlMsg::RemoteVolume { volume });
    }

    /// Mute this phone on the PC; remembered and re-sent after reconnects.
    pub fn set_remote_mute(&self, muted: bool) {
        self.send_sticky(ControlMsg::RemoteMute { muted });
    }

    /// Sends now if connected; dropped while disconnected (notifications, media buttons).
    pub fn send_control(&self, m: ControlMsg) {
        if let Some(s) = self.shared.session.lock().unwrap().as_ref() {
            let _ = s.send_control(m);
        }
    }

    /// Sends now and remembers it: the latest message of this kind is re-sent after every
    /// reconnect (volume, mute, battery, now playing, PC-audio request).
    pub fn send_sticky(&self, m: ControlMsg) {
        self.shared.sticky.lock().unwrap().insert(std::mem::discriminant(&m), m.clone());
        self.send_control(m);
    }

    /// Messages from the PC (media buttons, PC stream start/stop). Can be taken once.
    /// A synthetic `PcStreamStop` arrives when the connection drops.
    pub fn take_inbox(&self) -> Option<mpsc::UnboundedReceiver<ControlMsg>> {
        self.shared.inbox.lock().unwrap().take()
    }

    /// PC audio for the phone's speaker; silence while disconnected or not streaming.
    pub fn pull_pc_audio(&self, out: &mut [i16]) -> bool {
        match self.shared.session.lock().unwrap().as_ref() {
            Some(s) => s.pull_pc_audio(out),
            None => {
                out.fill(0);
                false
            }
        }
    }

    /// Whether the PC reports its own media playing (false while disconnected).
    pub fn pc_audio(&self) -> watch::Receiver<bool> {
        self.shared.pc_audio.subscribe()
    }

    pub fn send_marker(&self) {
        if let Some(s) = self.shared.session.lock().unwrap().as_ref() {
            let _ = s.send_marker(mono_us());
        }
    }

    pub fn stats(&self) -> SenderStats {
        self.shared.session.lock().unwrap().as_ref().map(|s| s.stats()).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        let _ = self.shared.shutdown.send(true);
        if let Some(s) = self.shared.session.lock().unwrap().take() {
            s.close();
        }
    }
}

#[derive(Clone)]
enum Target {
    Addr(SocketAddr),
    Host(String, u16),
}

/// Addresses to try, IPv4 first: the PC listens on IPv4 for sure, and `.local` names often
/// resolve to an IPv6 link-local address first.
pub fn order_addrs(mut addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addrs.sort_by_key(|a| a.is_ipv6());
    addrs.dedup();
    addrs
}

async fn resolve(t: &Target) -> Vec<SocketAddr> {
    match t {
        Target::Addr(a) => vec![*a],
        Target::Host(h, p) => {
            let q = (h.clone(), *p);
            // Offline (no internet, no DNS server) a name lookup can hang for a long time:
            // give up after 3 s so the reconnect loop keeps trying the PC.
            let lookup = tokio::task::spawn_blocking(move || {
                use std::net::ToSocketAddrs;
                q.to_socket_addrs().map(|i| i.collect::<Vec<_>>()).unwrap_or_default()
            });
            let found = match tokio::time::timeout(Duration::from_secs(3), lookup).await {
                Ok(Ok(v)) => v,
                _ => Vec::new(),
            };
            order_addrs(found)
        }
    }
}

async fn open_any(addrs: &[SocketAddr], id: &DeviceIdentity, pin: Option<Fingerprint>, name: &str) -> Result<PendingSession, SessionError> {
    let mut last = SessionError::Unexpected("PC address not found".into());
    for a in addrs {
        match SenderSession::open(*a, id, pin, name).await {
            Ok(p) => return Ok(p),
            Err(e) => last = e,
        }
    }
    Err(last)
}

async fn run(shared: Arc<Shared>, target: Target, id: DeviceIdentity, name: String) {
    let mut shutdown = shared.shutdown.subscribe();
    let mut backoff = Duration::from_millis(500);
    while !*shutdown.borrow() {
        shared.state.send_replace(ConnState::Connecting);
        let pin = *shared.server_fp.lock().unwrap();
        let attempt = async {
            let addrs = resolve(&target).await;
            let pending = open_any(&addrs, &id, pin, &name).await?;
            if pin.is_none() {
                shared.state.send_replace(ConnState::AwaitingApproval { code: pending.pairing_code() });
            }
            pending.accepted().await
        };
        let result = tokio::select! {
            r = attempt => r,
            _ = shutdown.changed() => break,
        };
        match result {
            Ok(mut session) => {
                backoff = Duration::from_millis(500);
                *shared.server_fp.lock().unwrap() = Some(session.server_fingerprint());
                if let Some(cfg) = *shared.stream_cfg.lock().unwrap() {
                    let _ = session.start(cfg);
                }
                for m in shared.sticky.lock().unwrap().values() {
                    let _ = session.send_control(m.clone());
                }
                if let Some(mut inbox) = session.take_inbox() {
                    let tx = shared.inbox_tx.clone();
                    tokio::spawn(async move {
                        while let Some(m) = inbox.recv().await {
                            if tx.send(m).is_err() {
                                break;
                            }
                        }
                    });
                }
                let mut pc_audio = session.pc_audio();
                let fwd = shared.clone();
                tokio::spawn(async move {
                    while pc_audio.changed().await.is_ok() {
                        let v = *pc_audio.borrow_and_update();
                        fwd.pc_audio.send_replace(v);
                    }
                });
                let conn = session.conn.clone();
                *shared.session.lock().unwrap() = Some(session);
                shared.state.send_replace(ConnState::Connected { rtt_ms: conn.rtt().as_secs_f32() * 1000.0 });
                loop {
                    tokio::select! {
                        _ = conn.closed() => break,
                        _ = tokio::time::sleep(Duration::from_secs(1)) => {
                            shared.state.send_replace(ConnState::Connected { rtt_ms: conn.rtt().as_secs_f32() * 1000.0 });
                        }
                        _ = shutdown.changed() => {
                            conn.close(quinn::VarInt::from_u32(CLOSE_SHUTDOWN), b"bye");
                            break;
                        }
                    }
                }
                shared.session.lock().unwrap().take();
                shared.pc_audio.send_replace(false);
                let _ = shared.inbox_tx.send(ControlMsg::PcStreamStop);
                // The PC forgot this phone: stop instead of asking to pair again and again.
                if matches!(map_closed(SessionError::Timeout, &conn), SessionError::Rejected) {
                    shared.state.send_replace(ConnState::Rejected);
                    return;
                }
                shared.state.send_replace(ConnState::Disconnected);
            }
            Err(SessionError::Rejected) => {
                shared.state.send_replace(ConnState::Rejected);
                return;
            }
            Err(_) => {
                shared.state.send_replace(ConnState::Disconnected);
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(backoff) => {}
            _ = shutdown.changed() => break,
        }
        backoff = (backoff * 2).min(Duration::from_secs(5));
    }
    shared.state.send_replace(ConnState::Disconnected);
}

#[cfg(test)]
mod order_tests {
    use super::order_addrs;

    #[test]
    fn ipv4_comes_first() {
        let v6: std::net::SocketAddr = "[fe80::1]:47820".parse().unwrap();
        let v4: std::net::SocketAddr = "192.168.1.4:47820".parse().unwrap();
        assert_eq!(order_addrs(vec![v6, v4, v4]), vec![v4, v6]);
    }
}
