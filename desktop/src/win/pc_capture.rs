//! Windows: "PC sound on the phone" via WASAPI loopback of the default output (cpal opens a
//! loopback stream when an input stream is built on an output device). Opus-encoded like Linux.
//! PC volume control and muting the PC while sending aren't available on Windows yet.

use bytes::Bytes;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use hb_core::audio::{AudioConfig, LatencyMode, OpusEncoder, SilenceGate};
use hb_core::proto::AudioPacket;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

pub fn config() -> AudioConfig {
    AudioConfig::for_mode(LatencyMode::Balanced)
}

pub struct PcCapture {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl PcCapture {
    pub fn start(send: impl Fn(Bytes) + Send + 'static) -> Result<Self, String> {
        let cfg = config();
        let channels = cfg.channels as usize;
        let (producer, mut consumer) = rtrb::RingBuffer::<i16>::new(cfg.sample_rate as usize * channels / 2);
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let st = stop.clone();
        let rate = cfg.sample_rate;
        let cap = std::thread::Builder::new()
            .name("pc-capture".into())
            .spawn(move || match open_loopback(rate, channels, producer) {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    while !st.load(Ordering::Relaxed) {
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
        Ok(Self { stop, threads: vec![cap, encoder] })
    }
}

impl Drop for PcCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn open_loopback(rate: u32, channels: usize, producer: rtrb::Producer<i16>) -> Result<cpal::Stream, String> {
    let dev = cpal::default_host().default_output_device().ok_or("no audio output device")?;
    let def = dev.default_output_config().map_err(|e| e.to_string())?;
    // Loopback must use the device's own mix format; convert to the phone's 48 kHz here.
    let config = def.config();
    let src_ch = config.channels as usize;
    let conv = crate::rate::Downsampler::new(config.sample_rate.0, rate, channels);
    let err = |e| eprintln!("pc capture: {e}");
    let stream = match def.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, src_ch, conv, producer, err),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, src_ch, conv, producer, err),
        cpal::SampleFormat::I32 => build::<i32>(&dev, &config, src_ch, conv, producer, err),
        f => return Err(format!("unsupported PC sound format {f}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn build<T: cpal::SizedSample>(
    dev: &cpal::Device,
    config: &cpal::StreamConfig,
    src_ch: usize,
    mut conv: crate::rate::Downsampler,
    mut producer: rtrb::Producer<i16>,
    err: impl FnMut(cpal::StreamError) + Send + 'static,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    f32: cpal::FromSample<T>,
{
    let mut frame = vec![0.0f32; src_ch];
    dev.build_input_stream(
        config,
        move |data: &[T], _| {
            for f in data.chunks_exact(src_ch) {
                for (d, &s) in frame.iter_mut().zip(f) {
                    *d = s.to_sample::<f32>();
                }
                conv.push(&frame, |s| {
                    let _ = producer.push(s);
                });
            }
        },
        err,
        None,
    )
}

pub fn pc_volume() -> Option<(f32, bool)> {
    None
}

pub fn set_pc_volume(_level: f32) {}

pub fn recover_stale_mute(_dir: &Path) {}

/// Muting the PC while sending isn't supported on Windows yet: a no-op.
pub struct SinkMute;

impl SinkMute {
    pub fn engage(_dir: &Path) -> SinkMute {
        SinkMute
    }
}
