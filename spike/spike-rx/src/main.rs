//! Phase 0 throwaway: receive raw PCM over UDP, play via `pw-play`, measure click latency.
//! Packet: [u32 seq BE][u64 phone_ts_us BE][480 frames * 2ch * i16 LE]
//! Marker: [0xFFFFFFFF][u64 phone_ts_us BE]
use std::io::Write;
use std::net::UdpSocket;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const FRAMES: usize = 480;
const PCM_BYTES: usize = FRAMES * 2 * 2;

fn main() -> std::io::Result<()> {
    let port: u16 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(47000);
    let sock = UdpSocket::bind(("0.0.0.0", port))?;
    sock.set_read_timeout(Some(Duration::from_millis(200)))?;
    eprintln!("spike-rx listening on udp/{port}");
    let mut player = Command::new("pw-play")
        .args(["--raw", "--format", "s16", "--rate", "48000", "--channels", "2", "--latency", "10ms", "--media-role", "Music", "-"])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut out = player.stdin.take().unwrap();

    let start = Instant::now();
    let now_ms = || start.elapsed().as_secs_f64() * 1000.0;
    let mut buf = [0u8; 4096];
    let (mut recv, mut lost, mut last_seq): (u64, u64, Option<u32>) = (0, 0, None);
    let mut last_arrival: Option<f64> = None;
    let mut jitters: Vec<f64> = Vec::new();
    let mut marker_at: Option<f64> = None;
    let mut latencies: Vec<f64> = Vec::new();
    let mut last_report = now_ms();

    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, _)) if n == 12 && buf[..4] == [0xFF; 4] => {
                marker_at = Some(now_ms());
            }
            Ok((n, _)) if n == 12 + PCM_BYTES => {
                let t = now_ms();
                let seq = u32::from_be_bytes(buf[..4].try_into().unwrap());
                if let Some(prev) = last_seq {
                    if seq > prev + 1 { lost += (seq - prev - 1) as u64; }
                }
                last_seq = Some(seq);
                recv += 1;
                if let Some(la) = last_arrival { jitters.push(((t - la) - 10.0).abs()); }
                last_arrival = Some(t);
                let pcm = &buf[12..n];
                if let Some(m) = marker_at {
                    // The packet is sent right after its last sample is captured; sample i is
                    // (FRAMES - i) / 48 ms older than the send time.
                    for i in 0..FRAMES {
                        let l = i16::from_le_bytes([pcm[i * 4], pcm[i * 4 + 1]]) as i32;
                        if l.abs() > 16384 {
                            let sample_age = (FRAMES - i) as f64 / 48.0;
                            let lat = t - sample_age - m;
                            latencies.push(lat);
                            println!("click: marker→capture+network = {lat:.1} ms (n={})", latencies.len());
                            marker_at = None;
                            break;
                        }
                    }
                    if marker_at.is_some_and(|m| t - m > 500.0) { println!("click: not found within 500 ms"); marker_at = None; }
                }
                if out.write_all(pcm).is_err() { eprintln!("pw-play exited"); break; }
            }
            Ok(_) => {}
            Err(_) => {}
        }
        if now_ms() - last_report > 1000.0 {
            last_report = now_ms();
            jitters.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let p = |q: f64| jitters.get(((jitters.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(0.0);
            if recv > 0 { eprintln!("rx {recv} pkts, lost {lost}, jitter p50 {:.1} ms p99 {:.1} ms", p(0.5), p(0.99)); }
            if !latencies.is_empty() {
                let mut l = latencies.clone();
                l.sort_by(|a, b| a.partial_cmp(b).unwrap());
                eprintln!("click latency p50 {:.1} ms p95 {:.1} ms over {} clicks", l[l.len() / 2], l[((l.len() - 1) as f64 * 0.95) as usize], l.len());
            }
            jitters.clear();
        }
    }
    Ok(())
}
