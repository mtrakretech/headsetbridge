//! End-to-end sender → receiver tests over 127.0.0.1.
use hb_core::audio::{AudioConfig, LatencyMode};
use hb_core::identity::DeviceIdentity;
use hb_core::session::{ConnState, ReceiverEvent, ReceiverServer, SenderSession, SenderSupervisor};
use hb_core::trust::TrustStore;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::timeout;

fn cfg() -> AudioConfig {
    AudioConfig::for_mode(LatencyMode::Balanced)
}

fn tone(i: usize) -> Vec<i16> {
    (0..960).map(|k| ((((i * 480 + k / 2) as f32) * 0.06).sin() * 8000.0) as i16).collect()
}

struct Pc {
    server: ReceiverServer,
    events: mpsc::Receiver<ReceiverEvent>,
    id: DeviceIdentity,
    trust: Arc<RwLock<TrustStore>>,
    _dir: tempfile::TempDir,
}

async fn pc_on(port: u16, id: Option<DeviceIdentity>, trust: Option<Arc<RwLock<TrustStore>>>) -> Pc {
    let dir = tempfile::tempdir().unwrap();
    let id = id.unwrap_or_else(|| DeviceIdentity::generate("pc").unwrap());
    let trust = trust.unwrap_or_else(|| Arc::new(RwLock::new(TrustStore::load(&dir.path().join("t.json")).unwrap())));
    let mut server = ReceiverServer::bind(port, id.clone(), trust.clone(), "Test PC".into()).await.unwrap();
    let events = server.take_events().unwrap();
    Pc { server, events, id, trust, _dir: dir }
}

fn addr(pc: &Pc) -> SocketAddr {
    format!("127.0.0.1:{}", pc.server.local_port()).parse().unwrap()
}

/// Next event, skipping connection presence (PhoneOnline/PhoneOffline).
async fn next_event(pc: &mut Pc) -> ReceiverEvent {
    loop {
        match next_raw(pc).await {
            ReceiverEvent::PhoneOnline { .. } | ReceiverEvent::PhoneOffline { .. } => continue,
            e => return e,
        }
    }
}

async fn next_raw(pc: &mut Pc) -> ReceiverEvent {
    timeout(Duration::from_secs(10), pc.events.recv()).await.expect("event timeout").expect("events closed")
}

/// Pairs `phone` with `pc` by approving its request.
async fn pair(pc: &mut Pc, phone: &DeviceIdentity) -> SenderSession {
    let pending = SenderSession::open(addr(pc), phone, None, "phone").await.unwrap();
    let phone_code = pending.pairing_code();
    match next_event(pc).await {
        ReceiverEvent::PairingRequest { fp, name, code } => {
            assert_eq!(fp, phone.fingerprint());
            assert_eq!(name, "phone");
            assert_eq!(code, phone_code, "both screens show the same code");
            pc.server.approve(fp, name);
        }
        _ => panic!("expected pairing request"),
    }
    timeout(Duration::from_secs(5), pending.accepted()).await.unwrap().unwrap()
}

#[tokio::test]
async fn pairing_approve_then_stream() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    assert!(pc.trust.read().unwrap().contains(&phone.fingerprint()));
    s.start(cfg()).unwrap();
    match next_event(&mut pc).await {
        ReceiverEvent::PhoneConnected { fp, config, .. } => {
            assert_eq!(fp, phone.fingerprint());
            assert_eq!(config, cfg());
        }
        _ => panic!("expected PhoneConnected"),
    }
}

#[tokio::test]
async fn pairing_reject_closes() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let pending = SenderSession::open(addr(&pc), &phone, None, "phone").await.unwrap();
    let ReceiverEvent::PairingRequest { fp, .. } = next_event(&mut pc).await else { panic!() };
    pc.server.reject(fp);
    assert!(timeout(Duration::from_secs(5), pending.accepted()).await.unwrap().is_err());
    assert!(!pc.trust.read().unwrap().contains(&fp));
}

#[tokio::test]
async fn server_survives_rejected_client() {
    let mut pc = pc_on(0, None, None).await;
    let stranger = DeviceIdentity::generate("stranger").unwrap();
    let pending = SenderSession::open(addr(&pc), &stranger, None, "stranger").await.unwrap();
    let ReceiverEvent::PairingRequest { fp, .. } = next_event(&mut pc).await else { panic!() };
    pc.server.reject(fp);
    assert!(pending.accepted().await.is_err());
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    s.start(cfg()).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PhoneConnected { .. }));
}

#[tokio::test]
async fn trusted_phone_needs_no_approval() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    pc.trust.write().unwrap().add(phone.fingerprint(), "phone".into());
    let (mut s, server_fp) = SenderSession::connect(addr(&pc), &phone, Some(pc.id.fingerprint()), "phone").await.unwrap();
    assert_eq!(server_fp, pc.id.fingerprint());
    s.start(cfg()).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PhoneConnected { .. }));
}

#[tokio::test]
async fn stream_1000_frames_loopback() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    s.start(cfg()).unwrap();
    let ReceiverEvent::PhoneConnected { mut audio, .. } = next_event(&mut pc).await else { panic!() };
    let sender = tokio::spawn(async move {
        for i in 0..1000 {
            s.push_pcm(&tone(i)).unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        s
    });
    let mut seqs = vec![];
    while let Ok(Some((pkt, _arrival))) = timeout(Duration::from_secs(2), audio.recv()).await {
        seqs.push(pkt.seq);
        if seqs.len() == 1000 {
            break;
        }
    }
    let s = sender.await.unwrap();
    seqs.sort();
    seqs.dedup();
    assert!(seqs.len() >= 999, "received {}", seqs.len());
    assert_eq!(s.stats().frames_sent, 1000);
}

#[tokio::test]
async fn silence_not_sent() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    s.start(cfg()).unwrap();
    for _ in 0..200 {
        s.push_pcm(&[0i16; 960]).unwrap();
    }
    assert_eq!(s.stats().frames_sent, 0);
    assert_eq!(s.stats().frames_gated, 200);
}

#[tokio::test]
async fn marker_delivered() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    s.start(cfg()).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PhoneConnected { .. }));
    s.send_marker(4242).unwrap();
    match next_event(&mut pc).await {
        ReceiverEvent::Marker { capture_ts_us, .. } => assert_eq!(capture_ts_us, 4242),
        _ => panic!("expected marker"),
    }
}

async fn wait_state(sup: &SenderSupervisor, want: fn(&ConnState) -> bool, secs: u64) -> bool {
    let mut rx = sup.subscribe();
    timeout(Duration::from_secs(secs), async {
        loop {
            if want(&rx.borrow_and_update()) {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    })
    .await
    .is_ok()
}

#[tokio::test]
async fn sender_reconnects_after_receiver_restart() {
    let mut pc = pc_on(0, None, None).await;
    let port = pc.server.local_port();
    let phone = DeviceIdentity::generate("phone").unwrap();
    pc.trust.write().unwrap().add(phone.fingerprint(), "phone".into());
    let sup = SenderSupervisor::spawn(addr(&pc), phone.clone(), Some(pc.id.fingerprint()), "phone".into());
    sup.start_stream(cfg());
    assert!(wait_state(&sup, |s| matches!(s, ConnState::Connected { .. }), 6).await);
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PhoneConnected { .. }));

    let (id, trust) = (pc.id.clone(), pc.trust.clone());
    drop(pc);
    assert!(wait_state(&sup, |s| !matches!(s, ConnState::Connected { .. }), 6).await);
    tokio::time::sleep(Duration::from_secs(1)).await;

    let mut pc2 = pc_on(port, Some(id), Some(trust)).await;
    assert!(wait_state(&sup, |s| matches!(s, ConnState::Connected { .. }), 6).await, "reconnected");
    let ReceiverEvent::PhoneConnected { mut audio, .. } = next_event(&mut pc2).await else { panic!("stream restarted") };
    for i in 0..20 {
        sup.push_pcm(&tone(i));
    }
    assert!(timeout(Duration::from_secs(2), audio.recv()).await.unwrap().is_some(), "frames flow again");
    sup.shutdown();
}

/// Review fix 1: a reconnect while the PC still holds the old connection must not let the
/// old connection's late disconnect tear down the new stream.
#[tokio::test]
async fn stale_disconnect_carries_old_conn_id() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s1 = pair(&mut pc, &phone).await;
    s1.start(cfg()).unwrap();
    let c1 = match next_event(&mut pc).await {
        ReceiverEvent::PhoneConnected { conn, .. } => conn,
        _ => panic!("expected PhoneConnected"),
    };
    let pin = Some(pc.id.fingerprint());
    let mut s2 = SenderSession::open(addr(&pc), &phone, pin, "phone").await.unwrap().accepted().await.unwrap();
    s2.start(cfg()).unwrap();
    let c2 = match next_event(&mut pc).await {
        ReceiverEvent::PhoneConnected { conn, .. } => conn,
        _ => panic!("expected PhoneConnected"),
    };
    assert_ne!(c1, c2);
    drop(s1);
    match next_event(&mut pc).await {
        ReceiverEvent::PhoneDisconnected { conn, .. } => assert_eq!(conn, c1, "disconnect names the old connection"),
        e => panic!("expected PhoneDisconnected, got {e:?}"),
    }
}

/// Review fix 2: a phone that drops during pairing and retries gets a fresh prompt, not a rejection.
#[tokio::test]
async fn pairing_retry_after_drop_gets_fresh_request() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let p1 = SenderSession::open(addr(&pc), &phone, None, "phone").await.unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PairingRequest { .. }));
    drop(p1);
    match next_event(&mut pc).await {
        ReceiverEvent::PairingEnded { fp } => assert_eq!(fp, phone.fingerprint()),
        e => panic!("expected PairingEnded, got {e:?}"),
    }
    let s = pair(&mut pc, &phone).await;
    drop(s);
}

/// Review fix 3: approving a prompt whose phone already left must not trust that phone.
#[tokio::test]
async fn late_approve_does_not_trust() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let p1 = SenderSession::open(addr(&pc), &phone, None, "phone").await.unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PairingRequest { .. }));
    drop(p1);
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PairingEnded { .. }));
    pc.server.approve(phone.fingerprint(), "phone".into());
    assert!(!pc.trust.read().unwrap().contains(&phone.fingerprint()));
}

/// Handy release Task 1: phone-side volume/mute controls reach the PC.
#[tokio::test]
async fn remote_volume_reaches_pc() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let s = pair(&mut pc, &phone).await;
    s.send_control(hb_core::proto::ControlMsg::RemoteVolume { volume: 0.4 }).unwrap();
    s.send_control(hb_core::proto::ControlMsg::RemoteMute { muted: true }).unwrap();
    match next_event(&mut pc).await {
        ReceiverEvent::RemoteVolume { fp, volume } => {
            assert_eq!(fp, phone.fingerprint());
            assert!((volume - 0.4).abs() < 1e-6);
        }
        e => panic!("expected RemoteVolume, got {e:?}"),
    }
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::RemoteMute { muted: true, .. }));
}

/// Handy release Task 1: the PC tells connected phones when its own media plays.
#[tokio::test]
async fn pc_audio_reaches_phone() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let s = pair(&mut pc, &phone).await;
    let mut rx = s.pc_audio();
    assert!(!*rx.borrow());
    // The connection registers for outgoing messages right after Welcome; give it a moment.
    tokio::time::sleep(Duration::from_millis(100)).await;
    pc.server.broadcast(hb_core::proto::ControlMsg::PcAudio { playing: true });
    timeout(Duration::from_secs(3), rx.changed()).await.expect("no PcAudio").unwrap();
    assert!(*rx.borrow());
}

/// Phase 3 Task 1: phone notifications, now-playing and battery reach the PC.
#[tokio::test]
async fn notify_now_playing_battery_reach_pc() {
    use hb_core::proto::ControlMsg;
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let s = pair(&mut pc, &phone).await;
    s.send_control(ControlMsg::Notify { id: "k1".into(), app: "Chat".into(), title: "Ana".into(), text: "hi".into(), call: false }).unwrap();
    s.send_control(ControlMsg::NotifyRemoved { id: "k1".into() }).unwrap();
    s.send_control(ControlMsg::NowPlaying { app: "Music".into(), title: "Song".into(), artist: "Band".into(), playing: true }).unwrap();
    s.send_control(ControlMsg::Battery { percent: 81, charging: true }).unwrap();
    match next_event(&mut pc).await {
        ReceiverEvent::Notify { fp, id, app, title, text, call } => {
            assert_eq!(fp, phone.fingerprint());
            assert_eq!((id.as_str(), app.as_str(), title.as_str(), text.as_str(), call), ("k1", "Chat", "Ana", "hi", false));
        }
        e => panic!("expected Notify, got {e:?}"),
    }
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::NotifyRemoved { id, .. } if id == "k1"));
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::NowPlaying { playing: true, title, .. } if title == "Song"));
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::Battery { percent: 81, charging: true, .. }));
}

/// Phase 3 Task 1: media buttons travel both ways.
#[tokio::test]
async fn media_command_both_ways() {
    use hb_core::proto::{ControlMsg, MediaCmd};
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    let mut inbox = s.take_inbox().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    pc.server.send_to(phone.fingerprint(), ControlMsg::MediaCommand { cmd: MediaCmd::Next });
    let m = timeout(Duration::from_secs(3), inbox.recv()).await.unwrap().unwrap();
    assert_eq!(m, ControlMsg::MediaCommand { cmd: MediaCmd::Next });
    s.send_control(ControlMsg::MediaCommand { cmd: MediaCmd::PlayPause }).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::MediaCommand { cmd: MediaCmd::PlayPause, .. }));
}

/// Phase 3 Task 1: the phone asks for PC sound; the PC streams it and the phone decodes it.
#[tokio::test]
async fn pc_audio_stream_reaches_phone() {
    use hb_core::audio::OpusEncoder;
    use hb_core::proto::{AudioPacket, ControlMsg};
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let s = pair(&mut pc, &phone).await;
    s.send_control(ControlMsg::RequestPcAudio { on: true }).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::RequestPcAudio { on: true, .. }));

    let c = cfg();
    pc.server.send_to(phone.fingerprint(), ControlMsg::PcStreamStart { config: c });
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut enc = OpusEncoder::new(&c).unwrap();
    let mut out = vec![0i16; 960];
    let mut heard = 0;
    // Live cadence: the PC sends a frame and the phone's speaker pulls one, every 10 ms.
    for i in 0..60usize {
        let payload = bytes::Bytes::from(enc.encode(&tone(i)[..c.samples_per_frame() * 2]).unwrap());
        let pkt = AudioPacket { seq: i as u32, capture_ts_us: i as u64 * 10_000, payload };
        pc.server.send_datagram(phone.fingerprint(), pkt.encode());
        tokio::time::sleep(Duration::from_millis(10)).await;
        if s.pull_pc_audio(&mut out) && out.iter().any(|&v| v.unsigned_abs() > 500) {
            heard += 1;
        }
    }
    assert!(heard > 5, "phone decoded only {heard} audible buffers");

    pc.server.send_to(phone.fingerprint(), ControlMsg::PcStreamStop);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!s.pull_pc_audio(&mut out), "stopped stream must give silence");
}

/// Phase 3 Task 1: the supervisor keeps sticky requests (PC audio, battery) across a PC restart.
#[tokio::test]
async fn supervisor_resends_pc_audio_request_after_reconnect() {
    use hb_core::proto::ControlMsg;
    let dir = tempfile::tempdir().unwrap();
    let pc_id = DeviceIdentity::generate("pc").unwrap();
    let phone = DeviceIdentity::generate("phone").unwrap();
    let trust = Arc::new(RwLock::new(TrustStore::load(&dir.path().join("t.json")).unwrap()));
    trust.write().unwrap().add(phone.fingerprint(), "phone".into());
    let mut pc = pc_on(0, Some(pc_id.clone()), Some(trust.clone())).await;
    let port = pc.server.local_port();
    let sup = SenderSupervisor::spawn(addr(&pc), phone.clone(), Some(pc_id.fingerprint()), "phone".into());
    sup.send_sticky(ControlMsg::RequestPcAudio { on: true });
    sup.send_sticky(ControlMsg::Battery { percent: 50, charging: false });
    let mut got_req = false;
    while !got_req {
        if let ReceiverEvent::RequestPcAudio { on: true, .. } = next_event(&mut pc).await {
            got_req = true;
        }
    }
    drop(pc);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut pc = pc_on(port, Some(pc_id), Some(trust)).await;
    let (mut req, mut bat) = (false, false);
    while !(req && bat) {
        match next_event(&mut pc).await {
            ReceiverEvent::RequestPcAudio { on: true, .. } => req = true,
            ReceiverEvent::Battery { percent: 50, .. } => bat = true,
            _ => {}
        }
    }
    sup.shutdown();
}

/// Phase 3 Task 2: the PC learns when a paired phone is online even if it never streams,
/// and when it leaves (so PC → phone audio and the sink mute can stop).
#[tokio::test]
async fn online_and_offline_events() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let s = pair(&mut pc, &phone).await;
    let online_conn = loop {
        match next_raw(&mut pc).await {
            ReceiverEvent::PhoneOnline { fp, conn, name, features } => {
                assert_eq!(fp, phone.fingerprint());
                assert_eq!(name, "phone");
                assert_eq!(features, hb_core::proto::FEATURES, "the phone says what it understands");
                break conn;
            }
            _ => continue,
        }
    };
    drop(s);
    loop {
        if let ReceiverEvent::PhoneOffline { fp, conn } = next_raw(&mut pc).await {
            assert_eq!(fp, phone.fingerprint());
            assert_eq!(conn, online_conn);
            break;
        }
    }
}

/// Phase 4: the PC reports playback progress and its volume; the phone seeks and sets volume.
#[tokio::test]
async fn progress_seek_and_pc_volume_both_ways() {
    use hb_core::proto::ControlMsg;
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    let mut inbox = s.take_inbox().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    pc.server.send_to(phone.fingerprint(), ControlMsg::Progress { position_ms: 61_000, length_ms: 240_000 });
    pc.server.send_to(phone.fingerprint(), ControlMsg::PcVolume { level: 0.4, muted: false });
    let a = timeout(Duration::from_secs(3), inbox.recv()).await.unwrap().unwrap();
    let b = timeout(Duration::from_secs(3), inbox.recv()).await.unwrap().unwrap();
    assert_eq!(a, ControlMsg::Progress { position_ms: 61_000, length_ms: 240_000 });
    assert_eq!(b, ControlMsg::PcVolume { level: 0.4, muted: false });
    s.send_control(ControlMsg::SeekTo { position_ms: 90_000 }).unwrap();
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::SeekTo { position_ms: 90_000, .. }));
    s.send_control(ControlMsg::SetPcVolume { level: 2.0 }).unwrap();
    match next_event(&mut pc).await {
        ReceiverEvent::SetPcVolume { level, .. } => assert_eq!(level, 1.0, "clamped to 0..=1"),
        e => panic!("unexpected {e:?}"),
    }
}

/// Feature 1 over a real connection: the PC clears, answers and rings the phone; the phone
/// marks a notification as answerable. The connection keeps working afterwards.
#[tokio::test]
async fn dismiss_reply_find_and_reply_flag_round_trip() {
    use hb_core::proto::ControlMsg;
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    let mut inbox = s.take_inbox().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let fp = phone.fingerprint();
    pc.server.send_to(fp, ControlMsg::DismissNotify { id: "k1".into() });
    pc.server.send_to(fp, ControlMsg::ReplyNotify { id: "k2".into(), text: "on my way".into() });
    pc.server.send_to(fp, ControlMsg::FindPhone { on: true });
    pc.server.send_to(fp, ControlMsg::PcVolume { level: 0.5, muted: false });
    let mut got = Vec::new();
    for _ in 0..4 {
        got.push(timeout(Duration::from_secs(3), inbox.recv()).await.unwrap().unwrap());
    }
    assert_eq!(
        got,
        vec![
            ControlMsg::DismissNotify { id: "k1".into() },
            ControlMsg::ReplyNotify { id: "k2".into(), text: "on my way".into() },
            ControlMsg::FindPhone { on: true },
            ControlMsg::PcVolume { level: 0.5, muted: false },
        ]
    );
    s.send_control(ControlMsg::NotifyActions { id: "k2".into(), can_reply: true }).unwrap();
    loop {
        if let ReceiverEvent::NotifyActions { id, can_reply, .. } = next_event(&mut pc).await {
            assert_eq!((id.as_str(), can_reply), ("k2", true));
            break;
        }
    }
}

/// Text messages, clipboard and a file go across and come back as the right events.
#[tokio::test]
async fn sms_clipboard_and_files_round_trip() {
    use hb_core::proto::ControlMsg;
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let mut s = pair(&mut pc, &phone).await;
    let mut inbox = s.take_inbox().unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let fp = phone.fingerprint();
    pc.server.send_to(fp, ControlMsg::SendSms { id: 9, to: "+9647501234567".into(), text: "hi".into() });
    pc.server.send_to(fp, ControlMsg::Clipboard { text: "from pc".into() });
    // A file from the PC, through the control handle like the app does.
    let ctl = pc.server.control_handle();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("a.txt");
    std::fs::write(&src, vec![7u8; 100_000]).unwrap();
    hb_core::files::send_file(&src, 5, |m| ctl.send_to(fp, m)).unwrap();
    let mut files = hb_core::files::Incoming::new(dir.path().join("in"));
    let mut saved = None;
    let mut others = Vec::new();
    while saved.is_none() {
        let m = timeout(Duration::from_secs(3), inbox.recv()).await.unwrap().unwrap();
        if !hb_core::files::is_file_msg(&m) {
            others.push(m);
        } else if let Some(hb_core::files::Event::Saved { path, .. }) = files.handle(&m) {
            saved = Some(path);
        }
    }
    assert_eq!(std::fs::read(saved.unwrap()).unwrap(), vec![7u8; 100_000]);
    assert_eq!(others, vec![ControlMsg::SendSms { id: 9, to: "+9647501234567".into(), text: "hi".into() }, ControlMsg::Clipboard { text: "from pc".into() }]);
    s.send_control(ControlMsg::SmsResult { id: 9, error: String::new() }).unwrap();
    s.send_control(ControlMsg::Clipboard { text: "from phone".into() }).unwrap();
    s.send_control(ControlMsg::FileOffer { id: 1, name: "b.bin".into(), size: 1 }).unwrap();
    let (mut sms, mut clip, mut file) = (false, false, false);
    while !(sms && clip && file) {
        match next_event(&mut pc).await {
            ReceiverEvent::SmsResult { id: 9, error, .. } => sms = error.is_empty(),
            ReceiverEvent::Clipboard { text, .. } => clip = text == "from phone",
            ReceiverEvent::File { msg: ControlMsg::FileOffer { id: 1, .. }, .. } => file = true,
            _ => {}
        }
    }
}

/// "Forget" on the PC drops the phone at once, and the phone stops instead of asking to pair again.
#[tokio::test]
async fn forgotten_phone_is_dropped_and_stops_retrying() {
    let mut pc = pc_on(0, None, None).await;
    let phone = DeviceIdentity::generate("phone").unwrap();
    let fp = phone.fingerprint();
    pc.trust.write().unwrap().add(fp, "phone".into());
    let sup = SenderSupervisor::spawn(addr(&pc), phone, Some(pc.id.fingerprint()), "phone".into());
    sup.start_stream(cfg());
    assert!(wait_state(&sup, |s| matches!(s, ConnState::Connected { .. }), 6).await);
    assert!(matches!(next_event(&mut pc).await, ReceiverEvent::PhoneConnected { .. }));

    pc.trust.write().unwrap().remove(&fp);
    pc.server.disconnect(fp);
    assert!(wait_state(&sup, |s| matches!(s, ConnState::Rejected), 6).await, "phone sees it was dropped");
    tokio::time::sleep(Duration::from_secs(2)).await;
    while let Ok(e) = pc.events.try_recv() {
        assert!(!matches!(e, ReceiverEvent::PairingRequest { .. }), "no pairing prompt after forgetting");
    }
    sup.shutdown();
}
