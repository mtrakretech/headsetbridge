//! One PipeWire playback stream per phone ("Phone audio — <name>"), fed from a lock-free
//! ring buffer. The stream has no fixed target, so it follows the default output device.

use hb_core::audio::AudioConfig;
use pipewire as pw;
use pw::{properties::properties, spa};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;

/// Ring capacity: 500 ms of stereo audio.
const RING_MS: usize = 500;
/// Quantum we ask PipeWire for (≈5.3 ms at 48 kHz).
const QUANTUM: u32 = 256;

pub struct PwPlayer {
    producer: Option<rtrb::Producer<i16>>,
    capacity: usize,
    channels: usize,
    rate: u32,
    volume: Arc<AtomicU32>,
    quit: pw::channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl PwPlayer {
    /// `stream_name` is what users see in the volume mixer; `node_name` must be unique.
    /// `role` is the PipeWire media role ("Music", "Notification"…).
    pub fn new(stream_name: &str, node_name: &str, cfg: &AudioConfig, role: &str) -> Result<Self, String> {
        Self::new_on(stream_name, node_name, cfg, role, "")
    }

    /// Like `new`, played on output `target` (a sink's node name; empty = the default output).
    pub fn new_on(stream_name: &str, node_name: &str, cfg: &AudioConfig, role: &str, target: &str) -> Result<Self, String> {
        let target = target.to_string();
        let channels = cfg.channels as usize;
        let rate = cfg.sample_rate;
        let capacity = rate as usize * channels * RING_MS / 1000;
        let (producer, consumer) = rtrb::RingBuffer::<i16>::new(capacity);
        let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let (quit_tx, quit_rx) = pw::channel::channel::<()>();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let vol = volume.clone();
        let (stream_name, node_name, role) = (stream_name.to_string(), node_name.to_string(), role.to_string());
        let thread = std::thread::Builder::new()
            .name(format!("pw-{node_name}"))
            .spawn(move || {
                if let Err(e) = run_loop(&stream_name, &node_name, &role, &target, rate, channels, consumer, vol, quit_rx, &ready_tx) {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { producer: Some(producer), capacity, channels, rate, volume, quit: quit_tx, thread: Some(thread) })
    }

    /// Queues interleaved samples; drops what doesn't fit (the ring holds 500 ms).
    pub fn write(&mut self, pcm: &[i16]) {
        let Some(p) = self.producer.as_mut() else { return };
        let n = pcm.len().min(p.slots());
        if let Ok(chunk) = p.write_chunk_uninit(n) {
            let written = chunk.fill_from_iter(pcm.iter().copied());
            debug_assert_eq!(written, n);
        }
    }

    /// Milliseconds of audio waiting in the ring buffer.
    pub fn fill_ms(&self) -> f32 {
        let free = self.producer.as_ref().map(|p| p.slots()).unwrap_or(self.capacity);
        let samples = self.capacity - free;
        (samples / self.channels) as f32 * 1000.0 / self.rate as f32
    }

    /// PipeWire-side output delay estimate (one quantum).
    pub fn output_delay_us(&self) -> u64 {
        QUANTUM as u64 * 1_000_000 / self.rate as u64
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(hb_core::audio::Limiter::clamp_volume(v).to_bits(), Ordering::Relaxed);
    }
}

/// Output devices to choose from: (node name, description). Empty if PipeWire's pulse
/// layer (pactl) isn't there; the default output is always available besides these.
pub fn outputs() -> Vec<(String, String)> {
    // pw-dump ships with PipeWire itself; pactl only with the pulse tools.
    if let Ok(out) = std::process::Command::new("pw-dump").output() {
        let list = parse_pw_dump(&String::from_utf8_lossy(&out.stdout));
        if !list.is_empty() {
            return list;
        }
    }
    let Ok(out) = std::process::Command::new("pactl").args(["--format=json", "list", "sinks"]).output() else { return Vec::new() };
    parse_sinks(&String::from_utf8_lossy(&out.stdout))
}

/// Audio sinks in `pw-dump` output: (node.name, node.description).
pub fn parse_pw_dump(json: &str) -> Vec<(String, String)> {
    let Ok(serde_json::Value::Array(v)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    v.iter()
        .filter_map(|o| {
            let p = &o["info"]["props"];
            if p["media.class"] != "Audio/Sink" {
                return None;
            }
            let name = p["node.name"].as_str()?.to_string();
            let desc = p["node.description"].as_str().unwrap_or(&name).to_string();
            (!name.starts_with("headsetbridge")).then_some((name, desc))
        })
        .collect()
}

pub fn parse_sinks(json: &str) -> Vec<(String, String)> {
    let Ok(serde_json::Value::Array(v)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    v.iter()
        .filter_map(|s| {
            let name = s["name"].as_str()?.to_string();
            let desc = s["description"].as_str().unwrap_or(&name).to_string();
            (!name.starts_with("headsetbridge")).then_some((name, desc))
        })
        .collect()
}

impl Drop for PwPlayer {
    fn drop(&mut self) {
        let _ = self.quit.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_loop(
    stream_name: &str,
    node_name: &str,
    role: &str,
    target: &str,
    rate: u32,
    channels: usize,
    mut consumer: rtrb::Consumer<i16>,
    volume: Arc<AtomicU32>,
    quit_rx: pw::channel::Receiver<()>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| e.to_string())?;
    let core = context.connect_rc(None).map_err(|e| format!("PipeWire not running? {e}"))?;
    let ml = mainloop.clone();
    let _quit = quit_rx.attach(mainloop.loop_(), move |_| ml.quit());

    let latency = format!("{QUANTUM}/{rate}");
    let mut props = properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_ROLE => role,
            *pw::keys::MEDIA_CATEGORY => "Playback",
            *pw::keys::MEDIA_NAME => stream_name,
            *pw::keys::APP_NAME => "HeadsetBridge",
            *pw::keys::NODE_NAME => node_name,
            *pw::keys::NODE_DESCRIPTION => stream_name,
            *pw::keys::NODE_LATENCY => latency.as_str(),
            *pw::keys::AUDIO_CHANNELS => channels.to_string().as_str(),
    };
    if !target.is_empty() {
        props.insert("target.object", target);
    }
    let stream = pw::stream::StreamBox::new(&core, stream_name, props).map_err(|e| e.to_string())?;

    let stride = channels * std::mem::size_of::<i16>();
    // Volume above 100% goes through a limiter so a boost gets louder without crackling.
    let mut limiter = hb_core::audio::Limiter::new(rate, channels);
    let mut scratch: Vec<i16> = Vec::with_capacity(8192);
    let _listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let requested = buffer.requested() as usize;
            let datas = buffer.datas_mut();
            let data = &mut datas[0];
            let mut n_frames = 0;
            if let Some(slice) = data.data() {
                n_frames = slice.len() / stride;
                if requested > 0 {
                    n_frames = n_frames.min(requested);
                }
                let gain = f32::from_bits(volume.load(Ordering::Relaxed));
                scratch.clear();
                // Underrun → silence, never a repeat of stale audio.
                scratch.extend((0..n_frames * channels).map(|_| consumer.pop().unwrap_or(0)));
                if gain != 1.0 {
                    limiter.process(&mut scratch, gain);
                }
                for (out, s) in slice[..n_frames * stride].as_chunks_mut::<2>().0.iter_mut().zip(&scratch) {
                    out.copy_from_slice(&s.to_le_bytes());
                }
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as _;
            *chunk.size_mut() = (stride * n_frames) as _;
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
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(|e| e.to_string())?;

    let _ = ready.send(Ok(()));
    mainloop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn sinks_are_listed_without_our_own() {
        let j = r#"[{"name":"alsa_output.usb-headset","description":"USB Headset"},{"name":"headsetbridge.pc-capture","description":"x"},{"name":"bluez_output.AA","description":"Buds"}]"#;
        let s = super::parse_sinks(j);
        assert_eq!(s, vec![("alsa_output.usb-headset".to_string(), "USB Headset".to_string()), ("bluez_output.AA".to_string(), "Buds".to_string())]);
        assert!(super::parse_sinks("not json").is_empty());
    }

    #[test]
    fn pw_dump_sinks_only() {
        let j = r#"[{"info":{"props":{"media.class":"Audio/Sink","node.name":"alsa_output.usb","node.description":"Headset"}}},
                    {"info":{"props":{"media.class":"Audio/Source","node.name":"mic"}}},
                    {"type":"PipeWire:Interface:Module","info":{}}]"#;
        assert_eq!(super::parse_pw_dump(j), vec![("alsa_output.usb".to_string(), "Headset".to_string())]);
    }
}
