//! Wire protocol: audio datagrams and length-prefixed control messages.

use crate::audio::AudioConfig;
use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: u16 = 1;

/// What this build understands beyond protocol 1. It rides after `Hello` / `Welcome` in the
/// same frame, where older builds never look (they ignore trailing bytes), so old and new
/// apps still talk. 0 = an older build: send it none of the messages marked "feature 1".
pub const FEATURES: u32 = 1;
const KIND_AUDIO: u8 = 1;
const HEADER_LEN: usize = 1 + 4 + 8;
pub const MAX_CTRL_FRAME: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("packet too short ({0} bytes)")]
    Short(usize),
    #[error("unknown packet kind {0}")]
    Kind(u8),
    #[error("control frame too large ({0} bytes)")]
    Oversize(usize),
    #[error("encoding: {0}")]
    Codec(#[from] postcard::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// One encoded audio frame. Wire layout: `[u8 kind=1][u32 seq BE][u64 capture_ts_us BE][payload]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPacket {
    pub seq: u32,
    pub capture_ts_us: u64,
    pub payload: Bytes,
}

impl AudioPacket {
    pub fn encode(&self) -> Bytes {
        let mut b = BytesMut::with_capacity(HEADER_LEN + self.payload.len());
        b.put_u8(KIND_AUDIO);
        b.put_u32(self.seq);
        b.put_u64(self.capture_ts_us);
        b.put_slice(&self.payload);
        b.freeze()
    }

    pub fn decode(b: &[u8]) -> Result<AudioPacket, ProtoError> {
        if b.len() < HEADER_LEN {
            return Err(ProtoError::Short(b.len()));
        }
        if b[0] != KIND_AUDIO {
            return Err(ProtoError::Kind(b[0]));
        }
        Ok(AudioPacket {
            seq: u32::from_be_bytes(b[1..5].try_into().unwrap()),
            capture_ts_us: u64::from_be_bytes(b[5..13].try_into().unwrap()),
            payload: Bytes::copy_from_slice(&b[13..]),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceKind {
    Phone,
    Pc,
}

/// Media buttons, sent either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlMsg {
    Hello {
        protocol: u16,
        device_name: String,
        device_kind: DeviceKind,
    },
    /// PC → phone: the phone is paired and may stream.
    Welcome {
        device_name: String,
    },
    StreamStart {
        config: AudioConfig,
    },
    StreamStop,
    Ping {
        t_us: u64,
    },
    Pong {
        t_us: u64,
    },
    LatencyMarker {
        capture_ts_us: u64,
    },
    /// Phone → PC: playback volume for this phone's stream (0.0–4.0, above 1.0 is a boost).
    RemoteVolume {
        volume: f32,
    },
    /// Phone → PC: mute this phone's stream on the PC.
    RemoteMute {
        muted: bool,
    },
    /// PC → phone: the PC's own media started/stopped (for two-way auto-pause).
    PcAudio {
        playing: bool,
    },
    /// Phone → PC: a notification was posted or updated. `call` marks an incoming call.
    Notify {
        id: String,
        app: String,
        title: String,
        text: String,
        call: bool,
    },
    /// Phone → PC: the notification `id` went away (read, dismissed, call answered).
    NotifyRemoved {
        id: String,
    },
    /// Either way: what the sender's media player shows.
    NowPlaying {
        app: String,
        title: String,
        artist: String,
        playing: bool,
    },
    /// Either way: press a media button on the other side's player.
    MediaCommand {
        cmd: MediaCmd,
    },
    /// Phone → PC: battery state.
    Battery {
        percent: u8,
        charging: bool,
    },
    /// Phone → PC: start (`true`) or stop sending the PC's sound to this phone.
    RequestPcAudio {
        on: bool,
    },
    /// PC → phone: PC audio datagrams follow, in this format.
    PcStreamStart {
        config: AudioConfig,
    },
    /// PC → phone: PC audio stopped.
    PcStreamStop,
    /// Either way: where the active player is in its track.
    Progress {
        position_ms: u64,
        length_ms: u64,
    },
    /// Either way: jump the other side's player to this point.
    SeekTo {
        position_ms: u64,
    },
    /// PC → phone: the PC's output volume (0.0..=1.0) and mute.
    PcVolume {
        level: f32,
        muted: bool,
    },
    /// Phone → PC: set the PC's output volume (0.0..=1.0).
    SetPcVolume {
        level: f32,
    },
    /// Phone → PC: pause (`true`) or leave alone the PC's own media while this phone plays.
    /// Phones send it only when turned off, so older PCs (which don't know it) never see it
    /// unless the user changes the default.
    PausePcMedia {
        on: bool,
    },
    // ---- Feature 1 (send only to a peer whose FEATURES >= 1) ----
    /// PC → phone: the user cleared this notification on the PC; clear it on the phone.
    DismissNotify {
        id: String,
    },
    /// PC → phone: answer this notification (a chat message) with `text`.
    ReplyNotify {
        id: String,
        text: String,
    },
    /// Phone → PC: what can be done with notification `id` from the PC.
    NotifyActions {
        id: String,
        can_reply: bool,
    },
    /// PC → phone: ring loudly (even on silent) until `on: false` or the user stops it.
    FindPhone {
        on: bool,
    },
    /// Either way: the sender's clipboard now holds this text (clipboard sync).
    Clipboard {
        text: String,
    },
    /// Either way: a file is coming (see `files`).
    FileOffer {
        id: u64,
        name: String,
        size: u64,
    },
    /// The next piece of file `id`, in order.
    FileChunk {
        id: u64,
        data: Vec<u8>,
    },
    /// All of file `id` was sent.
    FileDone {
        id: u64,
    },
    /// File `id` is abandoned (by either side).
    FileCancel {
        id: u64,
    },
    /// PC → phone: send a text message (only if the user allowed it on the phone).
    SendSms {
        id: u64,
        to: String,
        text: String,
    },
    /// Phone → PC: what happened to `SendSms` `id` (`error` empty when sent).
    SmsResult {
        id: u64,
        error: String,
    },
}

impl ControlMsg {
    /// The feature level a peer needs to understand this message.
    pub fn needs(&self) -> u32 {
        match self {
            ControlMsg::DismissNotify { .. }
            | ControlMsg::ReplyNotify { .. }
            | ControlMsg::NotifyActions { .. }
            | ControlMsg::FindPhone { .. }
            | ControlMsg::Clipboard { .. }
            | ControlMsg::FileOffer { .. }
            | ControlMsg::FileChunk { .. }
            | ControlMsg::FileDone { .. }
            | ControlMsg::FileCancel { .. }
            | ControlMsg::SendSms { .. }
            | ControlMsg::SmsResult { .. } => 1,
            _ => 0,
        }
    }
}

/// Write one length-prefixed (u32 BE) postcard frame.
pub async fn write_frame<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T) -> Result<(), ProtoError> {
    let body = postcard::to_allocvec(msg)?;
    if body.len() > MAX_CTRL_FRAME {
        return Err(ProtoError::Oversize(body.len()));
    }
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

/// Write `msg` followed by our feature level, in one frame (for `Hello` and `Welcome`).
pub async fn write_frame_ext<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T, features: u32) -> Result<(), ProtoError> {
    let mut body = postcard::to_allocvec(msg)?;
    body.extend(postcard::to_allocvec(&features)?);
    if body.len() > MAX_CTRL_FRAME {
        return Err(ProtoError::Oversize(body.len()));
    }
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf).await?;
    Ok(())
}

/// Read one frame written by `write_frame_ext`; an older peer's frame gives features 0.
pub async fn read_frame_ext<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> Result<(T, u32), ProtoError> {
    let body = read_body(r).await?;
    let (msg, rest) = postcard::take_from_bytes::<T>(&body)?;
    let features = postcard::from_bytes::<u32>(rest).unwrap_or(0);
    Ok((msg, features))
}

async fn read_body<R: AsyncRead + Unpin>(r: &mut R) -> Result<Vec<u8>, ProtoError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_CTRL_FRAME {
        return Err(ProtoError::Oversize(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    Ok(body)
}

/// Read control frames until the stream ends, skipping any this build can't decode (a newer
/// peer's message): the frame was read whole, so the stream stays in step.
pub async fn read_control<R: AsyncRead + Unpin>(r: &mut R) -> Result<ControlMsg, ProtoError> {
    loop {
        match read_frame::<_, ControlMsg>(r).await {
            Err(ProtoError::Codec(_)) => continue,
            other => return other,
        }
    }
}

/// Read one length-prefixed postcard frame; frames over 64 KiB are rejected.
pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> Result<T, ProtoError> {
    let body = read_body(r).await?;
    Ok(postcard::from_bytes(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioConfig, LatencyMode};
    use bytes::Bytes;

    fn hello() -> ControlMsg {
        ControlMsg::Hello { protocol: PROTOCOL_VERSION, device_name: "P".into(), device_kind: DeviceKind::Phone }
    }

    #[tokio::test]
    async fn new_hello_is_read_by_old_builds_and_old_hello_by_new() {
        let mut buf = Vec::new();
        write_frame_ext(&mut buf, &hello(), FEATURES).await.unwrap();
        // An older build uses plain read_frame and must still see a normal Hello.
        assert_eq!(read_frame::<_, ControlMsg>(&mut &buf[..]).await.unwrap(), hello());
        assert_eq!(read_frame_ext::<_, ControlMsg>(&mut &buf[..]).await.unwrap(), (hello(), FEATURES));
        let mut old = Vec::new();
        write_frame(&mut old, &hello()).await.unwrap();
        assert_eq!(read_frame_ext::<_, ControlMsg>(&mut &old[..]).await.unwrap(), (hello(), 0));
    }

    #[tokio::test]
    async fn unknown_messages_are_skipped_not_fatal() {
        let mut buf = Vec::new();
        // A message from a future build: variant index 250, which this build doesn't have.
        let body = [250u8, 1, 2, 3];
        buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
        buf.extend_from_slice(&body);
        write_frame(&mut buf, &ControlMsg::StreamStop).await.unwrap();
        assert_eq!(read_control(&mut &buf[..]).await.unwrap(), ControlMsg::StreamStop);
    }

    #[test]
    fn new_messages_need_feature_1() {
        assert_eq!(ControlMsg::DismissNotify { id: "a".into() }.needs(), 1);
        assert_eq!(ControlMsg::FindPhone { on: true }.needs(), 1);
        assert_eq!(ControlMsg::StreamStop.needs(), 0);
    }

    #[test]
    fn audio_packet_roundtrip() {
        let p = AudioPacket { seq: u32::MAX, capture_ts_us: 123, payload: Bytes::from(vec![7u8; 200]) };
        let enc = p.encode();
        assert_eq!(enc.len(), 13 + 200);
        assert_eq!(enc[0], 1);
        assert_eq!(AudioPacket::decode(&enc).unwrap(), p);
    }

    #[test]
    fn audio_packet_rejects_short() {
        assert!(AudioPacket::decode(&[1u8; 12]).is_err());
    }

    #[test]
    fn audio_packet_rejects_wrong_kind() {
        let mut enc = AudioPacket { seq: 1, capture_ts_us: 2, payload: Bytes::from_static(b"x") }.encode().to_vec();
        enc[0] = 9;
        assert!(AudioPacket::decode(&enc).is_err());
    }

    fn all_msgs() -> Vec<ControlMsg> {
        let cfg = AudioConfig { sample_rate: 48000, channels: 2, frame_ms: 10, bitrate_bps: 160_000, fec: false };
        let _ = LatencyMode::Balanced;
        vec![
            ControlMsg::Hello { protocol: PROTOCOL_VERSION, device_name: "POCO X4 GT".into(), device_kind: DeviceKind::Phone },
            ControlMsg::StreamStart { config: cfg },
            ControlMsg::Welcome { device_name: "Test PC".into() },
            ControlMsg::StreamStop,
            ControlMsg::Ping { t_us: 5 },
            ControlMsg::Pong { t_us: 6 },
            ControlMsg::LatencyMarker { capture_ts_us: 7 },
            ControlMsg::PausePcMedia { on: false },
        ]
    }

    #[tokio::test]
    async fn ctrl_roundtrip_all_variants() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        for m in all_msgs() {
            write_frame(&mut a, &m).await.unwrap();
            let got: ControlMsg = read_frame(&mut b).await.unwrap();
            assert_eq!(got, m);
        }
    }

    #[tokio::test]
    async fn ctrl_rejects_oversize() {
        use tokio::io::AsyncWriteExt;
        let (mut a, mut b) = tokio::io::duplex(4096);
        a.write_all(&70_000u32.to_be_bytes()).await.unwrap();
        assert!(read_frame::<_, ControlMsg>(&mut b).await.is_err());
    }
}
