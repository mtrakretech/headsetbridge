//! Android bindings for hb-core (UniFFI), plus one raw JNI hot path for PCM frames.
uniffi::setup_scaffolding!();

mod jni_hot;

use hb_core::audio::{AudioConfig, LatencyMode as CoreMode};
use hb_core::identity::{DeviceIdentity, Fingerprint};
use hb_core::session::{ConnState as CoreState, SenderSupervisor};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum HbError {
    #[error("{msg}")]
    Failed { msg: String },
}

fn fail(msg: impl std::fmt::Display) -> HbError {
    HbError::Failed { msg: msg.to_string() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LatencyMode {
    Low,
    Balanced,
    Stable,
}

impl From<LatencyMode> for CoreMode {
    fn from(m: LatencyMode) -> Self {
        match m {
            LatencyMode::Low => CoreMode::Low,
            LatencyMode::Balanced => CoreMode::Balanced,
            LatencyMode::Stable => CoreMode::Stable,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ConnState {
    Idle,
    Connecting,
    AwaitingApproval { code: String },
    Connected { rtt_ms: f32 },
    Disconnected,
    Rejected,
}

impl From<CoreState> for ConnState {
    fn from(s: CoreState) -> Self {
        match s {
            CoreState::Connecting => ConnState::Connecting,
            CoreState::AwaitingApproval { code } => ConnState::AwaitingApproval { code },
            CoreState::Connected { rtt_ms } => ConnState::Connected { rtt_ms },
            CoreState::Disconnected => ConnState::Disconnected,
            CoreState::Rejected => ConnState::Rejected,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, uniffi::Record)]
pub struct SenderStats {
    pub rtt_ms: f32,
    pub frames_sent: u64,
    pub frames_gated: u64,
    pub bytes_sent: u64,
}

#[uniffi::export(with_foreign)]
pub trait HbListener: Send + Sync {
    fn on_state_changed(&self, state: ConnState);
}

/// One phone-side engine. Kotlin keeps it alive for the app's lifetime; `handle()` is
/// valid exactly as long as this object is.
#[derive(uniffi::Object)]
pub struct HbSender {
    rt: tokio::runtime::Runtime,
    id: DeviceIdentity,
    device_name: String,
    sup: Mutex<Option<SenderSupervisor>>,
    scratch: Mutex<Vec<i16>>,
    listener: Arc<Mutex<Option<Arc<dyn HbListener>>>>,
}

#[uniffi::export]
impl HbSender {
    #[uniffi::constructor]
    pub fn new(data_dir: String, device_name: String) -> Result<Arc<Self>, HbError> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("hb-core").enable_all().build().map_err(fail)?;
        let id = DeviceIdentity::load_or_create(&PathBuf::from(data_dir), &device_name).map_err(fail)?;
        Ok(Arc::new(Self {
            rt,
            id,
            device_name,
            sup: Mutex::new(None),
            scratch: Mutex::new(Vec::with_capacity(960)),
            listener: Arc::new(Mutex::new(None)),
        }))
    }

    pub fn set_listener(&self, listener: Arc<dyn HbListener>) {
        *self.listener.lock().unwrap() = Some(listener);
    }

    /// Starts (or restarts) the connection loop. `pinned_fingerprint_hex = None` pairs
    /// with trust-on-first-use; the PC must approve and both screens show the same code.
    pub fn connect(&self, host: String, port: u16, pinned_fingerprint_hex: Option<String>) -> Result<(), HbError> {
        let addr: SocketAddr = (host.as_str(), port).to_socket_addrs().map_err(fail)?.next().ok_or_else(|| fail("no address for host"))?;
        let pin = pinned_fingerprint_hex.map(|h| Fingerprint::from_hex(&h)).transpose().map_err(fail)?;
        self.disconnect();
        let _guard = self.rt.enter();
        let sup = SenderSupervisor::spawn(addr, self.id.clone(), pin, self.device_name.clone());
        let mut states = sup.subscribe();
        let listener = self.listener.clone();
        self.rt.spawn(async move {
            loop {
                let s: ConnState = states.borrow_and_update().clone().into();
                let l = listener.lock().unwrap().clone();
                if let Some(l) = l {
                    l.on_state_changed(s);
                }
                if states.changed().await.is_err() {
                    break;
                }
            }
        });
        *self.sup.lock().unwrap() = Some(sup);
        Ok(())
    }

    pub fn start_stream(&self, mode: LatencyMode) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.start_stream(AudioConfig::for_mode(mode.into()));
        }
    }

    pub fn stop_stream(&self) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.stop_stream();
        }
    }

    pub fn send_latency_marker(&self) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.send_marker();
        }
    }

    pub fn disconnect(&self) {
        if let Some(s) = self.sup.lock().unwrap().take() {
            s.shutdown();
        }
    }

    pub fn state(&self) -> ConnState {
        self.sup.lock().unwrap().as_ref().map(|s| s.state().into()).unwrap_or(ConnState::Idle)
    }

    pub fn stats(&self) -> SenderStats {
        let s = self.sup.lock().unwrap().as_ref().map(|s| s.stats()).unwrap_or_default();
        SenderStats { rtt_ms: s.rtt_ms, frames_sent: s.frames_sent, frames_gated: s.frames_gated, bytes_sent: s.bytes_sent }
    }

    /// The PC's fingerprint once connected; persist it and pass it to `connect` next time.
    pub fn server_fingerprint_hex(&self) -> Option<String> {
        self.sup.lock().unwrap().as_ref().and_then(|s| s.server_fingerprint()).map(|f| f.to_hex())
    }

    /// The pairing code while waiting for approval on the PC.
    pub fn short_code(&self) -> Option<String> {
        match self.state() {
            ConnState::AwaitingApproval { code } => Some(code),
            _ => None,
        }
    }

    /// Opaque pointer for `NativeAudio.pushPcm`. Valid while this object is alive.
    pub fn handle(&self) -> u64 {
        self as *const HbSender as u64
    }
}

impl HbSender {
    /// Interleaved PCM16 little-endian bytes → one frame into the stream. Used by the JNI
    /// hot path; reuses a scratch buffer so no allocation happens per call.
    pub fn push_pcm_le(&self, bytes: &[u8]) {
        let mut scratch = self.scratch.lock().unwrap();
        scratch.clear();
        scratch.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.push_pcm(&scratch);
        }
    }
}

impl Drop for HbSender {
    fn drop(&mut self) {
        self.disconnect();
    }
}
