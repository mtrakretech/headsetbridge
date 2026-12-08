//! Receive-side playout for one stream: jitter buffer + Opus decoder, pulled at the
//! output device's pace.

use crate::audio::{AudioConfig, CodecError, JitterBuffer, OpusDecoder, Pop};
use crate::proto::AudioPacket;
use std::collections::VecDeque;

/// Jitter target range for a stream to the phone (Wi-Fi power save makes bursts common).
const MIN_TARGET_MS: u32 = 40;
const MAX_TARGET_MS: u32 = 200;

pub struct Playback {
    jitter: JitterBuffer,
    decoder: OpusDecoder,
    frame_len: usize,
    pending: VecDeque<i16>,
    /// How many samples in `pending` (from the front) are real decoded audio.
    real: usize,
}

impl Playback {
    pub fn new(cfg: &AudioConfig) -> Result<Self, CodecError> {
        Ok(Self {
            jitter: JitterBuffer::new(cfg.frame_ms, MIN_TARGET_MS, MAX_TARGET_MS),
            decoder: OpusDecoder::new(cfg)?,
            frame_len: cfg.samples_per_frame() * cfg.channels as usize,
            pending: VecDeque::new(),
            real: 0,
        })
    }

    pub fn push(&mut self, pkt: AudioPacket, arrival_us: u64) {
        self.jitter.push(pkt, arrival_us);
    }

    /// Fills `out` (interleaved PCM16). Gaps become silence. Returns true if any of it
    /// is real decoded audio.
    pub fn pull(&mut self, out: &mut [i16], now_us: u64) -> bool {
        let mut any = false;
        let mut filled = 0;
        while filled < out.len() {
            if self.pending.is_empty() {
                self.refill(now_us);
            }
            let take = (out.len() - filled).min(self.pending.len());
            for (i, v) in self.pending.drain(..take).enumerate() {
                out[filled + i] = v;
            }
            if self.real > 0 {
                any = true;
                self.real = self.real.saturating_sub(take);
            }
            filled += take;
        }
        any
    }

    fn refill(&mut self, now_us: u64) {
        let pcm = match self.jitter.pop(now_us) {
            Pop::Frame(b) => self.decoder.decode(Some(&b)).ok(),
            Pop::Missing => self.decoder.decode(None).ok(),
            Pop::Underrun => None,
        };
        match pcm {
            Some(pcm) if pcm.len() == self.frame_len => {
                self.real = self.frame_len;
                self.pending.extend(pcm);
            }
            _ => {
                self.real = 0;
                self.pending.extend(std::iter::repeat_n(0, self.frame_len));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioConfig, LatencyMode, OpusEncoder};
    use crate::proto::AudioPacket;
    use bytes::Bytes;

    fn sine(cfg: &AudioConfig, f: usize) -> Vec<i16> {
        let n = cfg.samples_per_frame();
        (0..n * 2).map(|i| ((((f * n + i / 2) as f32) / 48000.0 * 440.0 * std::f32::consts::TAU).sin() * 10000.0) as i16).collect()
    }

    #[test]
    fn playback_decodes_pushed_frames() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut enc = OpusEncoder::new(&cfg).unwrap();
        let mut pb = Playback::new(&cfg).unwrap();
        let frame_us = cfg.frame_ms as u64 * 1000;
        let mut out = vec![0i16; cfg.samples_per_frame() * 2];
        let mut real = 0;
        let mut energy = 0f64;
        // Live cadence: one frame arrives, one frame is played, every 10 ms.
        for f in 0..30usize {
            let now = 1_000_000 + f as u64 * frame_us;
            let payload = Bytes::from(enc.encode(&sine(&cfg, f)).unwrap());
            pb.push(AudioPacket { seq: f as u32, capture_ts_us: f as u64 * frame_us, payload }, now);
            if pb.pull(&mut out, now) {
                real += 1;
            }
            energy += out.iter().map(|&s| (s as f64).powi(2)).sum::<f64>();
        }
        assert!(real >= 10, "only {real} frames had audio");
        assert!(energy > 1e9, "decoded audio is near-silent: {energy}");
    }

    #[test]
    fn playback_underrun_gives_silence() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut pb = Playback::new(&cfg).unwrap();
        let mut out = vec![123i16; 1000];
        assert!(!pb.pull(&mut out, 5_000_000));
        assert!(out.iter().all(|&s| s == 0));
    }

    #[test]
    fn playback_fills_odd_sized_requests() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut enc = OpusEncoder::new(&cfg).unwrap();
        let mut pb = Playback::new(&cfg).unwrap();
        for f in 0..40 {
            let payload = Bytes::from(enc.encode(&sine(&cfg, f)).unwrap());
            pb.push(AudioPacket { seq: f as u32, capture_ts_us: f as u64 * 10_000, payload }, f as u64 * 10_000);
        }
        // AudioTrack asks for whatever its buffer wants, not whole Opus frames.
        let mut out = vec![0i16; 1234];
        let mut any = false;
        for i in 0..10u64 {
            any |= pb.pull(&mut out, 400_000 + i * 10_000);
        }
        assert!(any);
    }
}
