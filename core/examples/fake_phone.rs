//! Test sender: streams a 440 Hz tone to a PC like a phone would, with a latency click
//! every 3 s. Usage: cargo run -p hb-core --example fake_phone -- [host:port]
use hb_core::audio::{AudioConfig, LatencyMode};
use hb_core::identity::DeviceIdentity;
use hb_core::session::{ConnState, SenderSupervisor};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:47820".into()).parse().expect("host:port");
    let dir = std::env::temp_dir().join("hb-fake-phone");
    let id = DeviceIdentity::load_or_create(&dir, "fake").expect("identity");
    let sup = SenderSupervisor::spawn(addr, id, None, "fake".into());
    let mut states = sup.subscribe();
    tokio::spawn(async move {
        loop {
            eprintln!("state: {:?}", *states.borrow_and_update());
            if states.changed().await.is_err() {
                break;
            }
        }
    });
    let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
    sup.start_stream(cfg);
    // A track on "the phone's player", so the PC's media controls have something to show.
    sup.send_sticky(hb_core::proto::ControlMsg::NowPlaying { app: "Music".into(), title: "Test tone".into(), artist: "Fake phone".into(), playing: true });
    if std::env::var_os("HB_FAKE_CLIP").is_some() {
        sup.send_sticky(hb_core::proto::ControlMsg::Clipboard { text: "copied on the fake phone".into() });
    }
    // Print what the PC asks of the phone (media keys, clear, reply, find).
    if let Some(mut inbox) = sup.take_inbox() {
        tokio::spawn(async move {
            while let Some(m) = inbox.recv().await {
                eprintln!("from PC: {m:?}");
            }
        });
    }
    let n = cfg.samples_per_frame();
    let mut tick = tokio::time::interval(Duration::from_millis(cfg.frame_ms as u64));
    let mut phase = 0.0f32;
    for frame in 0..u64::MAX {
        tick.tick().await;
        let click = frame % 300 == 0 && frame > 0;
        let pcm: Vec<i16> = (0..n * 2)
            .map(|i| {
                if click && i < 480 {
                    // 5 ms, 1 kHz square burst (survives Opus; a Nyquist-rate square would not).
                    return if ((i / 2) / 24) % 2 == 0 { 30000 } else { -30000 };
                }
                if i % 2 == 0 {
                    phase += 440.0 * std::f32::consts::TAU / 48000.0;
                }
                (phase.sin() * 6000.0) as i16
            })
            .collect();
        if click && matches!(sup.state(), ConnState::Connected { .. }) {
            sup.send_marker();
        }
        sup.push_pcm(&pcm);
    }
}
