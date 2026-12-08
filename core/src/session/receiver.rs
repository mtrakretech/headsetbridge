//! PC side: accept phones, run pairing approval, deliver audio packets and control events.

use super::{CLOSE_PROTOCOL, CLOSE_REJECTED, CLOSE_SHUTDOWN, mono_us};
use crate::audio::AudioConfig;
use crate::identity::{DeviceIdentity, Fingerprint, pairing_code};
use crate::proto::{AudioPacket, ControlMsg, PROTOCOL_VERSION, read_frame, write_frame};
use crate::transport::{peer_fingerprint, server_config};
use crate::trust::TrustStore;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const PAIRING_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_PENDING_PAIRINGS: usize = 4;
const AUDIO_QUEUE: usize = 512;

#[derive(Debug)]
pub enum ReceiverEvent {
    /// An unknown phone wants to pair; show `code` and call `approve` or `reject`.
    PairingRequest { fp: Fingerprint, name: String, code: String },
    /// A paired phone started streaming. Packets arrive with their arrival time (µs).
    PhoneConnected { fp: Fingerprint, name: String, config: AudioConfig, audio: mpsc::Receiver<(AudioPacket, u64)> },
    /// The phone stopped streaming or disconnected.
    PhoneDisconnected { fp: Fingerprint },
    Marker { fp: Fingerprint, capture_ts_us: u64, arrival_us: u64 },
}

struct Inner {
    id: DeviceIdentity,
    name: String,
    trust: Arc<RwLock<TrustStore>>,
    pending: Mutex<HashMap<Fingerprint, oneshot::Sender<bool>>>,
    events: mpsc::Sender<ReceiverEvent>,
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
        let addr: SocketAddr = ([0, 0, 0, 0], port).into();
        let endpoint = quinn::Endpoint::server(cfg, addr)?;
        let (tx, rx) = mpsc::channel(64);
        let inner = Arc::new(Inner { id, name, trust, pending: Mutex::new(HashMap::new()), events: tx });
        let ep = endpoint.clone();
        let accept_inner = inner.clone();
        tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                tokio::spawn(handle(accept_inner.clone(), incoming));
            }
        });
        Ok(Self { endpoint, inner, events: Some(rx) })
    }

    /// The event stream; can be taken once.
    pub fn take_events(&mut self) -> Option<mpsc::Receiver<ReceiverEvent>> {
        self.events.take()
    }

    pub fn local_port(&self) -> u16 {
        self.endpoint.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// Trusts the phone (persisted) and lets its pending connection continue.
    pub fn approve(&self, fp: Fingerprint, name: String) {
        {
            let mut t = self.inner.trust.write().unwrap();
            t.add(fp, name);
            if let Err(e) = t.save() {
                log_err("saving trust store", &e);
            }
        }
        if let Some(tx) = self.inner.pending.lock().unwrap().remove(&fp) {
            let _ = tx.send(true);
        }
    }

    pub fn reject(&self, fp: Fingerprint) {
        if let Some(tx) = self.inner.pending.lock().unwrap().remove(&fp) {
            let _ = tx.send(false);
        }
    }
}

impl Drop for ReceiverServer {
    fn drop(&mut self) {
        self.endpoint.close(quinn::VarInt::from_u32(CLOSE_SHUTDOWN), b"shutdown");
    }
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
    let name = match tokio::time::timeout(HELLO_TIMEOUT, read_frame::<_, ControlMsg>(&mut recv)).await {
        Ok(Ok(ControlMsg::Hello { protocol, device_name, .. })) if protocol == PROTOCOL_VERSION => device_name,
        _ => return close(&conn, CLOSE_PROTOCOL, b"bad hello"),
    };

    let trusted = inner.trust.read().unwrap().contains(&fp);
    if !trusted && !await_approval(&inner, fp, &name).await {
        return close(&conn, CLOSE_REJECTED, b"rejected");
    }
    if write_frame(&mut send, &ControlMsg::Welcome { device_name: inner.name.clone() }).await.is_err() {
        return;
    }

    // Control reads run in their own task: `read_frame` is not cancel-safe inside select!.
    let (ctrl_tx, mut ctrl_rx) = mpsc::channel::<ControlMsg>(16);
    tokio::spawn(async move {
        while let Ok(m) = read_frame::<_, ControlMsg>(&mut recv).await {
            if ctrl_tx.send(m).await.is_err() {
                break;
            }
        }
    });

    let mut audio_tx: Option<mpsc::Sender<(AudioPacket, u64)>> = None;
    loop {
        tokio::select! {
            m = ctrl_rx.recv() => match m {
                Some(ControlMsg::StreamStart { config }) => {
                    let (tx, rx) = mpsc::channel(AUDIO_QUEUE);
                    audio_tx = Some(tx);
                    let _ = inner.events.send(ReceiverEvent::PhoneConnected { fp, name: name.clone(), config, audio: rx }).await;
                }
                Some(ControlMsg::StreamStop) => {
                    if audio_tx.take().is_some() {
                        let _ = inner.events.send(ReceiverEvent::PhoneDisconnected { fp }).await;
                    }
                }
                Some(ControlMsg::LatencyMarker { capture_ts_us }) => {
                    let _ = inner.events.send(ReceiverEvent::Marker { fp, capture_ts_us, arrival_us: mono_us() }).await;
                }
                Some(ControlMsg::Ping { t_us }) => {
                    let _ = write_frame(&mut send, &ControlMsg::Pong { t_us }).await;
                }
                Some(_) => {}
                None => break,
            },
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
    if audio_tx.is_some() {
        let _ = inner.events.send(ReceiverEvent::PhoneDisconnected { fp }).await;
    }
}

/// Emits a pairing request and waits for the user's decision (30 s timeout = reject).
async fn await_approval(inner: &Arc<Inner>, fp: Fingerprint, name: &str) -> bool {
    let rx = {
        let mut pending = inner.pending.lock().unwrap();
        if pending.len() >= MAX_PENDING_PAIRINGS || pending.contains_key(&fp) {
            return false;
        }
        let (tx, rx) = oneshot::channel();
        pending.insert(fp, tx);
        rx
    };
    let code = pairing_code(&inner.id.fingerprint(), &fp);
    let _ = inner.events.send(ReceiverEvent::PairingRequest { fp, name: name.to_string(), code }).await;
    let decision = matches!(tokio::time::timeout(PAIRING_TIMEOUT, rx).await, Ok(Ok(true)));
    inner.pending.lock().unwrap().remove(&fp);
    decision
}
