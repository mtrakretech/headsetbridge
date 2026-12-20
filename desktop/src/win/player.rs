//! Windows: one WASAPI output stream (via cpal) per phone, fed from a lock-free ring buffer.
//! Same interface as the Linux PipeWire player. The stream is opened in the device's own mix
//! format (any rate, any channel count, f32/i16) with the phone audio converted to it, and it
//! moves to the new default device when headphones are plugged in or the old one goes away.

use crate::rate::Upsampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hb_core::audio::AudioConfig;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Ring capacity: 500 ms of stereo audio.
const RING_MS: usize = 500;
/// Typical WASAPI shared-mode period (10 ms).
const PERIOD_US: u64 = 10_000;
/// How often the default output device is checked for a change.
const DEVICE_POLL: Duration = Duration::from_secs(2);

pub struct PwPlayer {
    producer: Option<rtrb::Producer<i16>>,
    capacity: usize,
    channels: usize,
    rate: u32,
    volume: Arc<AtomicU32>,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PwPlayer {
    /// The names are kept for the Linux API; Windows shows the app's name in the mixer.
    pub fn new(stream_name: &str, node_name: &str, cfg: &AudioConfig, role: &str) -> Result<Self, String> {
        Self::new_on(stream_name, node_name, cfg, role, "")
    }

    /// Like `new`, on the output device named `target` (empty = the default device).
    pub fn new_on(_stream_name: &str, node_name: &str, cfg: &AudioConfig, _role: &str, target: &str) -> Result<Self, String> {
        let target = target.to_string();
        let channels = cfg.channels as usize;
        let rate = cfg.sample_rate;
        let capacity = rate as usize * channels * RING_MS / 1000;
        let (producer, consumer) = rtrb::RingBuffer::<i16>::new(capacity);
        let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let quit = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (vol, q) = (volume.clone(), quit.clone());
        // cpal streams aren't Send on Windows: own the stream on its own thread.
        let thread = std::thread::Builder::new()
            .name(format!("out-{node_name}"))
            .spawn(move || run_output(rate, channels, consumer, vol, q, ready_tx, target))
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { producer: Some(producer), capacity, channels, rate, volume, quit, thread: Some(thread) })
    }

    /// Queues interleaved samples; drops what doesn't fit (the ring holds 500 ms).
    pub fn write(&mut self, pcm: &[i16]) {
        let Some(p) = self.producer.as_mut() else { return };
        let n = pcm.len().min(p.slots());
        if let Ok(chunk) = p.write_chunk_uninit(n) {
            chunk.fill_from_iter(pcm.iter().copied());
        }
    }

    /// Milliseconds of audio waiting in the ring buffer.
    pub fn fill_ms(&self) -> f32 {
        let free = self.producer.as_ref().map(|p| p.slots()).unwrap_or(self.capacity);
        let samples = self.capacity - free;
        (samples / self.channels) as f32 * 1000.0 / self.rate as f32
    }

    /// Output delay estimate (one WASAPI period).
    pub fn output_delay_us(&self) -> u64 {
        PERIOD_US
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(hb_core::audio::Limiter::clamp_volume(v).to_bits(), Ordering::Relaxed);
    }
}

impl Drop for PwPlayer {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
        self.producer = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The device named `target` if it is plugged in, else the default one.
fn pick(host: &cpal::Host, target: &str) -> Option<cpal::Device> {
    use cpal::traits::{DeviceTrait, HostTrait};
    if !target.is_empty()
        && let Ok(mut devs) = host.output_devices()
        && let Some(d) = devs.find(|d| d.name().ok().as_deref() == Some(target))
    {
        return Some(d);
    }
    host.default_output_device()
}

/// Output devices to choose from: (name, name).
pub fn outputs() -> Vec<(String, String)> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host().output_devices().map(|ds| ds.filter_map(|d| d.name().ok()).map(|n| (n.clone(), n)).collect()).unwrap_or_default()
}

/// Owns the output stream: opens it on the default device, then reopens it whenever the
/// default device changes or the stream reports an error (device unplugged, format change).
fn run_output(
    rate: u32,
    channels: usize,
    consumer: rtrb::Consumer<i16>,
    volume: Arc<AtomicU32>,
    quit: Arc<AtomicBool>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
    target: String,
) {
    let host = cpal::default_host();
    let consumer = Arc::new(Mutex::new(consumer));
    let broken = Arc::new(AtomicBool::new(false));
    let mut ready = Some(ready);
    let mut stream: Option<cpal::Stream> = None;
    let mut device: Option<String> = None;
    let mut last_check = Instant::now();
    while !quit.load(Ordering::Relaxed) {
        let due = last_check.elapsed() >= DEVICE_POLL;
        if due {
            last_check = Instant::now();
        }
        let current = || pick(&host, &target).and_then(|d| cpal::traits::DeviceTrait::name(&d).ok());
        let moved = due && stream.is_some() && current() != device;
        if stream.is_none() || moved || broken.swap(false, Ordering::Relaxed) {
            drop(stream.take());
            device = current();
            match open_stream(&host, &target, rate, channels, consumer.clone(), volume.clone(), broken.clone()) {
                Ok(s) => {
                    stream = Some(s);
                    if let Some(r) = ready.take() {
                        let _ = r.send(Ok(()));
                    }
                }
                Err(e) => {
                    // First open failing is reported to the caller; later failures (no device
                    // right now) are retried on the next poll.
                    if let Some(r) = ready.take() {
                        let _ = r.send(Err(e));
                        return;
                    }
                    eprintln!("audio output: {e}");
                    std::thread::sleep(DEVICE_POLL);
                    continue;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn open_stream(
    host: &cpal::Host,
    target: &str,
    rate: u32,
    channels: usize,
    consumer: Arc<Mutex<rtrb::Consumer<i16>>>,
    volume: Arc<AtomicU32>,
    broken: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let dev = pick(host, target).ok_or("no audio output device (plug in speakers or headphones)")?;
    let def = dev.default_output_config().map_err(|e| format!("audio output device: {e}"))?;
    let config: cpal::StreamConfig = def.config();
    let err = move |e: cpal::StreamError| {
        eprintln!("audio output: {e}");
        broken.store(true, Ordering::Relaxed);
    };
    let stream = match def.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, rate, channels, consumer, volume, err),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, rate, channels, consumer, volume, err),
        cpal::SampleFormat::I32 => build::<i32>(&dev, &config, rate, channels, consumer, volume, err),
        cpal::SampleFormat::U16 => build::<u16>(&dev, &config, rate, channels, consumer, volume, err),
        f => return Err(format!("unsupported audio output format {f}")),
    }
    .map_err(|e| format!("couldn't open audio output: {e}"))?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    rate: u32,
    channels: usize,
    consumer: Arc<Mutex<rtrb::Consumer<i16>>>,
    volume: Arc<AtomicU32>,
    err: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, cpal::BuildStreamError> {
    let out_ch = config.channels as usize;
    let mut conv = Upsampler::new(rate, channels, config.sample_rate.0);
    let mut limiter = hb_core::audio::Limiter::new(rate, channels);
    let mut buf: Vec<i16> = Vec::with_capacity(rate as usize * channels / 10);
    let mut mix: Vec<f32> = Vec::new();
    dev.build_output_stream(
        config,
        move |out: &mut [T], _| {
            let v = f32::from_bits(volume.load(Ordering::Relaxed));
            let frames = out.len() / out_ch.max(1);
            let want = conv.needed(frames) * channels;
            buf.clear();
            if let Ok(mut c) = consumer.try_lock() {
                let n = want.min(c.slots());
                if let Ok(chunk) = c.read_chunk(n) {
                    buf.extend(chunk);
                }
            }
            limiter.process(&mut buf, v);
            mix.clear();
            mix.resize(out.len(), 0.0);
            conv.process(&buf, &mut mix, out_ch);
            for (o, &m) in out.iter_mut().zip(&mix) {
                *o = T::from_sample(m);
            }
        },
        err,
        None,
    )
}
