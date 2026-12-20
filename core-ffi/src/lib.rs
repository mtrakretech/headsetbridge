//! Android bindings for hb-core (UniFFI), plus one raw JNI hot path for PCM frames.
uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod jni_hot;

use hb_core::audio::{AudioConfig, LatencyMode as CoreMode};
use hb_core::identity::{DeviceIdentity, Fingerprint};
use hb_core::session::{ConnState as CoreState, SenderSupervisor};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
}

impl From<MediaCmd> for hb_core::proto::MediaCmd {
    fn from(c: MediaCmd) -> Self {
        match c {
            MediaCmd::PlayPause => Self::PlayPause,
            MediaCmd::Next => Self::Next,
            MediaCmd::Previous => Self::Previous,
        }
    }
}

impl From<hb_core::proto::MediaCmd> for MediaCmd {
    fn from(c: hb_core::proto::MediaCmd) -> Self {
        match c {
            hb_core::proto::MediaCmd::PlayPause => Self::PlayPause,
            hb_core::proto::MediaCmd::Next => Self::Next,
            hb_core::proto::MediaCmd::Previous => Self::Previous,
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
    /// The PC's own media started (`true`) or stopped playing.
    fn on_pc_audio(&self, playing: bool);
    /// The PC pressed a media button for the phone's player.
    fn on_media_command(&self, cmd: MediaCmd);
    /// The PC started (`true`) or stopped sending its sound; pull it with `NativeAudio.pullPcm`.
    fn on_pc_stream(&self, active: bool);
    /// What the PC's media player shows.
    fn on_pc_now_playing(&self, app: String, title: String, artist: String, playing: bool);
    /// Where the PC's player is in its track (0 length = unknown).
    fn on_pc_progress(&self, position_ms: u64, length_ms: u64);
    /// The PC's output volume (0.0–1.0) and mute.
    fn on_pc_volume(&self, level: f32, muted: bool);
    /// The user cleared notification `id` on the PC: clear it on the phone.
    fn on_dismiss_notify(&self, id: String);
    /// The user answered notification `id` on the PC with `text`.
    fn on_reply_notify(&self, id: String, text: String);
    /// "Find my phone" from the PC: ring loudly (`true`) or stop.
    fn on_find_phone(&self, on: bool);
    /// The PC copied text: put it on the phone's clipboard (clipboard sync).
    fn on_clipboard(&self, text: String);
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
    play_scratch: Mutex<Vec<i16>>,
    /// Peak of the last captured frame, 0.0–1.0, as f32 bits.
    level: std::sync::atomic::AtomicU32,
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
            play_scratch: Mutex::new(Vec::with_capacity(3840)),
            level: std::sync::atomic::AtomicU32::new(0),
            listener: Arc::new(Mutex::new(None)),
        }))
    }

    pub fn set_listener(&self, listener: Arc<dyn HbListener>) {
        *self.listener.lock().unwrap() = Some(listener);
    }

    /// Starts (or restarts) the connection loop. `pinned_fingerprint_hex = None` pairs
    /// with trust-on-first-use; the PC must approve and both screens show the same code.
    pub fn connect(&self, host: String, port: u16, pinned_fingerprint_hex: Option<String>) -> Result<(), HbError> {
        let host = host.trim().trim_end_matches('.').to_string();
        if host.is_empty() {
            return Err(fail("no PC address"));
        }
        let pin = pinned_fingerprint_hex.map(|h| Fingerprint::from_hex(&h)).transpose().map_err(fail)?;
        self.disconnect();
        let _guard = self.rt.enter();
        let sup = SenderSupervisor::spawn_host(host, port, self.id.clone(), pin, self.device_name.clone());
        let mut states = sup.subscribe();
        if let Some(mut inbox) = sup.take_inbox() {
            let l = self.listener.clone();
            self.rt.spawn(async move {
                use hb_core::proto::ControlMsg as M;
                while let Some(m) = inbox.recv().await {
                    let Some(l) = l.lock().unwrap().clone() else { continue };
                    match m {
                        M::MediaCommand { cmd } => l.on_media_command(cmd.into()),
                        M::PcStreamStart { .. } => l.on_pc_stream(true),
                        M::PcStreamStop => l.on_pc_stream(false),
                        M::NowPlaying { app, title, artist, playing } => l.on_pc_now_playing(app, title, artist, playing),
                        M::Progress { position_ms, length_ms } => l.on_pc_progress(position_ms, length_ms),
                        M::PcVolume { level, muted } => l.on_pc_volume(level, muted),
                        M::DismissNotify { id } => l.on_dismiss_notify(id),
                        M::ReplyNotify { id, text } => l.on_reply_notify(id, text),
                        M::FindPhone { on } => l.on_find_phone(on),
                        M::Clipboard { text } => l.on_clipboard(text),
                        _ => {}
                    }
                }
            });
        }
        let mut pc_audio = sup.pc_audio();
        let pc_listener = self.listener.clone();
        self.rt.spawn(async move {
            while pc_audio.changed().await.is_ok() {
                let playing = *pc_audio.borrow_and_update();
                let l = pc_listener.lock().unwrap().clone();
                if let Some(l) = l {
                    l.on_pc_audio(playing);
                }
            }
        });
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

    /// Interleaved samples in one audio frame for `mode`: `push_pcm` takes exactly this many.
    pub fn frame_samples(&self, mode: LatencyMode) -> u32 {
        let c = AudioConfig::for_mode(mode.into());
        (c.samples_per_frame() * c.channels as usize) as u32
    }

    /// One frame of interleaved 48 kHz stereo PCM16 into the stream (iOS broadcast path).
    pub fn push_pcm(&self, pcm: Vec<i16>) {
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0;
        self.level.store(peak.to_bits(), std::sync::atomic::Ordering::Relaxed);
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.push_pcm(&pcm);
        }
    }

    /// `samples` interleaved PCM16 of the PC's sound (silence when none).
    pub fn pull_pcm(&self, samples: u32) -> Vec<i16> {
        let mut pcm = vec![0i16; samples as usize];
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.pull_pc_audio(&mut pcm);
        }
        pcm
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

    /// Playback volume for this phone on the PC (0.0–4.0); kept across reconnects.
    pub fn set_remote_volume(&self, volume: f32) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.set_remote_volume(volume);
        }
    }

    /// Mutes this phone on the PC; kept across reconnects.
    pub fn set_remote_mute(&self, muted: bool) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.set_remote_mute(muted);
        }
    }

    /// Forwards a phone notification (or an incoming call when `call`) to the PC.
    pub fn notify(&self, id: String, app: String, title: String, text: String, call: bool) {
        self.control(hb_core::proto::ControlMsg::Notify { id, app: clip(app, 80), title: clip(title, 200), text: clip(text, 1000), call });
    }

    /// The phone's clipboard text, for the PC (clipboard sync).
    pub fn clipboard(&self, text: String) {
        self.control(hb_core::proto::ControlMsg::Clipboard { text: clip(text, 60_000) });
    }

    /// What the PC may do with notification `id` (send after `notify`).
    pub fn notify_actions(&self, id: String, can_reply: bool) {
        self.control(hb_core::proto::ControlMsg::NotifyActions { id, can_reply });
    }

    /// The notification `id` went away.
    pub fn notify_removed(&self, id: String) {
        self.control(hb_core::proto::ControlMsg::NotifyRemoved { id });
    }

    /// What the phone's media player shows; remembered across reconnects.
    pub fn now_playing(&self, app: String, title: String, artist: String, playing: bool) {
        self.sticky(hb_core::proto::ControlMsg::NowPlaying { app: clip(app, 80), title: clip(title, 200), artist: clip(artist, 200), playing });
    }

    /// Battery state; remembered across reconnects.
    pub fn battery(&self, percent: u8, charging: bool) {
        self.sticky(hb_core::proto::ControlMsg::Battery { percent, charging });
    }

    /// Pause the PC's own music and videos while this phone plays (the default), or not;
    /// kept across reconnects.
    pub fn set_pause_pc_media(&self, on: bool) {
        self.sticky(hb_core::proto::ControlMsg::PausePcMedia { on });
    }

    /// Ask the PC to send (or stop sending) its sound to this phone; kept across reconnects.
    pub fn request_pc_audio(&self, on: bool) {
        self.sticky(hb_core::proto::ControlMsg::RequestPcAudio { on });
    }

    /// Jump the PC's player to this point in its track.
    pub fn seek_to(&self, position_ms: u64) {
        self.control(hb_core::proto::ControlMsg::SeekTo { position_ms });
    }

    /// Set the PC's output volume (0.0–1.0).
    pub fn set_pc_volume(&self, level: f32) {
        self.control(hb_core::proto::ControlMsg::SetPcVolume { level: level.clamp(0.0, 1.0) });
    }

    /// Press a media button on the PC's player.
    pub fn media_command(&self, cmd: MediaCmd) {
        self.control(hb_core::proto::ControlMsg::MediaCommand { cmd: cmd.into() });
    }

    /// Peak level of the most recent captured frame, 0.0–1.0 (for a meter).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(std::sync::atomic::Ordering::Relaxed))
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
    pub fn native_handle(&self) -> u64 {
        self as *const HbSender as u64
    }
}

/// Cuts a string to at most `max` characters (keeps control frames small).
fn clip(s: String, max: usize) -> String {
    if s.chars().count() <= max { s } else { s.chars().take(max).collect() }
}

impl HbSender {
    fn control(&self, m: hb_core::proto::ControlMsg) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.send_control(m);
        }
    }

    fn sticky(&self, m: hb_core::proto::ControlMsg) {
        if let Some(s) = self.sup.lock().unwrap().as_ref() {
            s.send_sticky(m);
        }
    }

    /// Fills `out` with PC audio as interleaved PCM16 LE bytes (silence when none).
    /// Returns true if any of it is real audio. Used by the JNI hot path.
    pub fn pull_pcm_le(&self, out: &mut [u8]) -> bool {
        let mut pcm = self.play_scratch.lock().unwrap();
        pcm.clear();
        pcm.resize(out.len() / 2, 0);
        let real = match self.sup.lock().unwrap().as_ref() {
            Some(s) => s.pull_pc_audio(&mut pcm),
            None => false,
        };
        for (o, v) in out.as_chunks_mut::<2>().0.iter_mut().zip(pcm.iter()) {
            o.copy_from_slice(&v.to_le_bytes());
        }
        real
    }

    /// Interleaved PCM16 little-endian bytes → one frame into the stream. Used by the JNI
    /// hot path; reuses a scratch buffer so no allocation happens per call.
    pub fn push_pcm_le(&self, bytes: &[u8]) {
        let mut scratch = self.scratch.lock().unwrap();
        scratch.clear();
        scratch.extend(bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]])));
        let peak = scratch.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0;
        self.level.store(peak.to_bits(), std::sync::atomic::Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_without_pc_gives_silence() {
        let dir = tempfile::tempdir().unwrap();
        let s = HbSender::new(dir.path().to_string_lossy().into(), "t".into()).unwrap();
        let mut buf = vec![0x55u8; 1920];
        assert!(!s.pull_pcm_le(&mut buf));
        assert!(buf.iter().all(|&b| b == 0));
    }

    #[test]
    fn media_cmd_maps_both_ways() {
        for c in [MediaCmd::PlayPause, MediaCmd::Next, MediaCmd::Previous] {
            let core: hb_core::proto::MediaCmd = c.into();
            assert_eq!(MediaCmd::from(core), c);
        }
    }
}
