//! "PC sound on the phone": capture what the PC plays (the default output's monitor),
//! Opus-encode it and hand packets to the hub. Optionally mutes the PC's output meanwhile;
//! the monitor still carries the signal when the sink is muted.

use bytes::Bytes;
use hb_core::audio::{AudioConfig, LatencyMode, OpusEncoder, SilenceGate};
use hb_core::proto::AudioPacket;
use pipewire as pw;
use pw::{properties::properties, spa};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

const MARKER: &str = "pc_sink_muted";

pub fn config() -> AudioConfig {
    AudioConfig::for_mode(LatencyMode::Balanced)
}

/// Running capture: dropping it stops the PipeWire stream and the encoder.
pub struct PcCapture {
    quit: pw::channel::Sender<()>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl PcCapture {
    /// Starts capturing the default output; `send` gets one encoded datagram per 10 ms
    /// of non-silent audio.
    pub fn start(send: impl Fn(Bytes) + Send + 'static) -> Result<Self, String> {
        let cfg = config();
        let channels = cfg.channels as usize;
        let (producer, mut consumer) = rtrb::RingBuffer::<i16>::new(cfg.sample_rate as usize * channels / 2);
        let (quit_tx, quit_rx) = pw::channel::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let pw_thread = std::thread::Builder::new()
            .name("pw-pc-capture".into())
            .spawn(move || {
                if let Err(e) = capture_loop(cfg.sample_rate, channels, producer, quit_rx, &ready_tx) {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;

        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let encoder = std::thread::Builder::new()
            .name("pc-encode".into())
            .spawn(move || {
                let Ok(mut enc) = OpusEncoder::new(&cfg) else { return };
                let mut gate = SilenceGate::new(cfg.sample_rate, 1000);
                let frame_len = cfg.samples_per_frame() * channels;
                let mut frame = Vec::with_capacity(frame_len);
                let start = Instant::now();
                let mut seq = 0u32;
                while !st.load(Ordering::Relaxed) {
                    if consumer.slots() < frame_len {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                        continue;
                    }
                    frame.clear();
                    if let Ok(chunk) = consumer.read_chunk(frame_len) {
                        frame.extend(chunk);
                    }
                    if !gate.should_send(&frame) {
                        continue;
                    }
                    let Ok(payload) = enc.encode(&frame) else { continue };
                    let pkt = AudioPacket { seq, capture_ts_us: start.elapsed().as_micros() as u64, payload: Bytes::from(payload) };
                    seq = seq.wrapping_add(1);
                    send(pkt.encode());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { quit: quit_tx, stop, threads: vec![pw_thread, encoder] })
    }
}

impl Drop for PcCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.quit.send(());
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn capture_loop(
    rate: u32,
    channels: usize,
    mut producer: rtrb::Producer<i16>,
    quit_rx: pw::channel::Receiver<()>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
    let core = context.connect_rc(None).map_err(|e| format!("PipeWire not running? {e}"))?;
    let ml = mainloop.clone();
    let _quit = quit_rx.attach(mainloop.loop_(), move |_| ml.quit());
    let latency = format!("256/{rate}");
    let stream = pw::stream::StreamBox::new(
        &core,
        "PC sound to phone",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Music",
            *pw::keys::APP_NAME => "HeadsetBridge",
            *pw::keys::NODE_NAME => "headsetbridge.pc-capture",
            *pw::keys::NODE_LATENCY => latency.as_str(),
            // Record what the default output plays (its monitor), not a microphone.
            "stream.capture.sink" => "true",
        },
    )
    .map_err(|e| e.to_string())?;

    let _listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let datas = buffer.datas_mut();
            let data = &mut datas[0];
            let (off, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            if let Some(bytes) = data.data() {
                let end = (off + size).min(bytes.len());
                let samples = bytes[off.min(end)..end].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]));
                let n = (size / 2).min(producer.slots());
                if let Ok(chunk) = producer.write_chunk_uninit(n) {
                    chunk.fill_from_iter(samples);
                }
            }
        })
        .register()
        .map_err(|e| e.to_string())?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::S16LE);
    info.set_rate(rate);
    info.set_channels(channels as u32);
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(spa::pod::Object { type_: spa::sys::SPA_TYPE_OBJECT_Format, id: spa::sys::SPA_PARAM_EnumFormat, properties: info.into() }),
    )
    .map_err(|e| format!("{e:?}"))?
    .0
    .into_inner();
    let mut params = [spa::pod::Pod::from_bytes(&values).ok_or("bad format pod")?];
    stream
        .connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|e| e.to_string())?;
    let _ = ready.send(Ok(()));
    mainloop.run();
    Ok(())
}

/// "Volume: 0.40 [MUTED]" → (0.4, true). Boosted volumes read as 1.0.
pub fn parse_volume(wpctl_get_volume: &str) -> Option<(f32, bool)> {
    let v: f32 = wpctl_get_volume.trim().strip_prefix("Volume:")?.split_whitespace().next()?.parse().ok()?;
    Some((v.clamp(0.0, 1.0), parse_muted(wpctl_get_volume)))
}

/// The default output's volume and mute, if PipeWire answers.
pub fn pc_volume() -> Option<(f32, bool)> {
    let out = std::process::Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout))
}

/// Sets the default output's volume (0.0..=1.0).
pub fn set_pc_volume(level: f32) {
    let l = format!("{:.2}", level.clamp(0.0, 1.0));
    if let Err(e) = std::process::Command::new("wpctl").args(["set-volume", "@DEFAULT_AUDIO_SINK@", &l]).status() {
        eprintln!("pc volume: {e}");
    }
}

pub fn parse_muted(wpctl_get_volume: &str) -> bool {
    wpctl_get_volume.contains("[MUTED]")
}

/// `wpctl inspect` starts with "id 46, type …".
pub fn parse_node_id(wpctl_inspect: &str) -> Option<u32> {
    wpctl_inspect.strip_prefix("id ")?.split(',').next()?.trim().parse().ok()
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(MARKER)
}

pub fn write_marker(dir: &Path, sink: u32) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(marker_path(dir), sink.to_string());
}

/// A sink we muted before a crash: returns its id and forgets it.
pub fn take_stale_marker(dir: &Path) -> Option<u32> {
    let id = std::fs::read_to_string(marker_path(dir)).ok()?.trim().parse().ok();
    let _ = std::fs::remove_file(marker_path(dir));
    id
}

fn wpctl(args: &[&str]) -> Option<String> {
    let out = Command::new("wpctl").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Unmutes a sink left muted by a previous run that did not exit cleanly.
pub fn recover_stale_mute(dir: &Path) {
    if let Some(id) = take_stale_marker(dir) {
        let _ = wpctl(&["set-mute", &id.to_string(), "0"]);
    }
}

/// Mutes the default output while alive, if it was not muted already; restores on drop.
pub struct SinkMute {
    sink: Option<u32>,
    dir: PathBuf,
}

impl SinkMute {
    pub fn engage(dir: &Path) -> SinkMute {
        let sink = wpctl(&["inspect", "@DEFAULT_AUDIO_SINK@"]).and_then(|s| parse_node_id(&s));
        let already = wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).is_none_or(|s| parse_muted(&s));
        let sink = match sink {
            Some(id) if !already => {
                write_marker(dir, id);
                let _ = wpctl(&["set-mute", &id.to_string(), "1"]);
                Some(id)
            }
            _ => None,
        };
        SinkMute { sink, dir: dir.to_path_buf() }
    }
}

impl Drop for SinkMute {
    fn drop(&mut self) {
        if let Some(id) = self.sink.take() {
            let _ = wpctl(&["set-mute", &id.to_string(), "0"]);
            let _ = take_stale_marker(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_volume() {
        assert_eq!(parse_volume("Volume: 0.40 [MUTED]\n"), Some((0.4, true)));
        assert_eq!(parse_volume("Volume: 1.00\n"), Some((1.0, false)));
        assert_eq!(parse_volume("Volume: 1.50\n"), Some((1.0, false)), "boosted reads as full");
        assert_eq!(parse_volume("nope"), None);
    }

    #[test]
    fn parses_wpctl_mute_state() {
        assert!(parse_muted("Volume: 1.00 [MUTED]\n"));
        assert!(!parse_muted("Volume: 0.30\n"));
    }

    #[test]
    fn parses_sink_id_from_inspect() {
        assert_eq!(parse_node_id("id 46, type PipeWire:Interface:Node\n    * alsa.card = \"2\""), Some(46));
        assert_eq!(parse_node_id("nonsense"), None);
    }

    #[test]
    fn stale_marker_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(take_stale_marker(dir.path()), None);
        write_marker(dir.path(), 46);
        assert_eq!(take_stale_marker(dir.path()), Some(46));
        assert_eq!(take_stale_marker(dir.path()), None, "marker removed after recovery");
    }
}

/// Needs a running PipeWire session: `cargo test -p hb-desktop real_capture -- --ignored`.
/// Mutes the default output first, so the test tone is never heard.
#[cfg(test)]
mod real {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    #[ignore]
    fn real_capture_while_sink_muted() {
        let dir = tempfile::tempdir().unwrap();
        let was = wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).unwrap();
        let mute = SinkMute::engage(dir.path());
        assert!(parse_muted(&wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).unwrap()));
        let packets = Arc::new(AtomicUsize::new(0));
        let p = packets.clone();
        let cap = PcCapture::start(move |_| {
            p.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        let wav = std::env::var("HB_TONE_WAV").expect("HB_TONE_WAV");
        let status = Command::new("pw-play").args(["--volume", "0.3", &wav]).status().unwrap();
        assert!(status.success());
        drop(cap);
        drop(mute);
        assert_eq!(wpctl(&["get-volume", "@DEFAULT_AUDIO_SINK@"]).unwrap(), was, "mute state restored");
        let n = packets.load(Ordering::Relaxed);
        assert!(n > 50, "only {n} packets from 1 s of tone");
    }
}
