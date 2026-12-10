//! Windows: one WASAPI output stream (via cpal) per phone, fed from a lock-free ring buffer.
//! Same interface as the Linux PipeWire player. Follows the default output device.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hb_core::audio::AudioConfig;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::JoinHandle;

/// Ring capacity: 500 ms of stereo audio.
const RING_MS: usize = 500;
/// Typical WASAPI shared-mode period (10 ms).
const PERIOD_US: u64 = 10_000;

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
    pub fn new(_stream_name: &str, node_name: &str, cfg: &AudioConfig, _role: &str) -> Result<Self, String> {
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
            .spawn(move || match open_stream(rate, channels, consumer, vol) {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    while !q.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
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

fn open_stream(rate: u32, channels: usize, mut consumer: rtrb::Consumer<i16>, volume: Arc<AtomicU32>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("no audio output device")?;
    let config = cpal::StreamConfig { channels: channels as u16, sample_rate: cpal::SampleRate(rate), buffer_size: cpal::BufferSize::Default };
    let mut limiter = hb_core::audio::Limiter::new(rate, channels);
    let mut buf: Vec<i16> = Vec::with_capacity(rate as usize * channels / 10);
    let stream = dev
        .build_output_stream(
            &config,
            move |out: &mut [f32], _| {
                let v = f32::from_bits(volume.load(Ordering::Relaxed));
                let n = out.len().min(consumer.slots());
                buf.clear();
                if let Ok(chunk) = consumer.read_chunk(n) {
                    buf.extend(chunk);
                }
                limiter.process(&mut buf, v);
                for (i, o) in out.iter_mut().enumerate() {
                    *o = buf.get(i).map_or(0.0, |&s| s as f32 / 32768.0);
                }
            },
            |e| eprintln!("audio output: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
