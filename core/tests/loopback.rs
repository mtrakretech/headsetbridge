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

async fn next_event(pc: &mut Pc) -> ReceiverEvent {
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
