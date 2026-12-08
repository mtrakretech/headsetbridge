//! Drives HbSender exactly as the Android app will, against a real ReceiverServer.
use hb_core::identity::DeviceIdentity;
use hb_core::session::{ReceiverEvent, ReceiverServer};
use hb_core::trust::TrustStore;
use hb_core_ffi::{ConnState, HbSender, LatencyMode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

fn tone_le(i: usize) -> Vec<u8> {
    (0..960).flat_map(|k| (((((i * 480 + k / 2) as f32) * 0.05).sin() * 9000.0) as i16).to_le_bytes()).collect()
}

#[test]
fn hbsender_lifecycle_against_loopback_receiver() {
    let server_rt = tokio::runtime::Runtime::new().unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let dir = tempfile::tempdir().unwrap();
    let port = {
        let received = received.clone();
        let trust_path = dir.path().join("pc-trust.json");
        server_rt.block_on(async move {
            let trust = Arc::new(RwLock::new(TrustStore::load(&trust_path).unwrap()));
            let mut server = ReceiverServer::bind(0, DeviceIdentity::generate("pc").unwrap(), trust, "PC".into()).await.unwrap();
            let port = server.local_port();
            let mut events = server.take_events().unwrap();
            tokio::spawn(async move {
                while let Some(ev) = events.recv().await {
                    match ev {
                        ReceiverEvent::PairingRequest { fp, name, .. } => server.approve(fp, name),
                        ReceiverEvent::PhoneConnected { mut audio, .. } => {
                            let received = received.clone();
                            tokio::spawn(async move {
                                while audio.recv().await.is_some() {
                                    received.fetch_add(1, Ordering::Relaxed);
                                }
                            });
                        }
                        _ => {}
                    }
                }
            });
            port
        })
    };

    let phone_dir = dir.path().join("phone");
    let sender = HbSender::new(phone_dir.to_string_lossy().into_owned(), "Test phone".into()).unwrap();
    sender.connect("127.0.0.1".into(), port, None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !matches!(sender.state(), ConnState::Connected { .. }) {
        assert!(Instant::now() < deadline, "never connected: {:?}", sender.state());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(sender.server_fingerprint_hex().is_some(), "server fingerprint learned for pinning");
    sender.start_stream(LatencyMode::Balanced);
    std::thread::sleep(Duration::from_millis(100));
    for i in 0..100 {
        sender.push_pcm_le(&tone_le(i));
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(received.load(Ordering::Relaxed) >= 99, "received {}", received.load(Ordering::Relaxed));
    assert!(sender.stats().frames_sent >= 99);
    sender.disconnect();
}
