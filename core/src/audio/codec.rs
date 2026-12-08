//! Opus encoder/decoder wrappers over PCM16 interleaved frames.

use crate::audio::AudioConfig;
use rusty_opus::Application;

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("frame has {got} samples, expected {want}")]
    FrameLen { got: usize, want: usize },
    #[error("opus: {0:?}")]
    Opus(rusty_opus::Error),
}

impl From<rusty_opus::Error> for CodecError {
    fn from(e: rusty_opus::Error) -> Self {
        CodecError::Opus(e)
    }
}

const MAX_PACKET: usize = 1500;

pub struct OpusEncoder {
    inner: rusty_opus::OpusEncoder,
    frame: usize,
    channels: usize,
    scratch: Vec<f32>,
    out: Vec<u8>,
}

impl OpusEncoder {
    pub fn new(cfg: &AudioConfig) -> Result<Self, CodecError> {
        let app = if cfg.frame_ms < 10 { Application::RestrictedLowDelay } else { Application::Audio };
        let mut inner = rusty_opus::OpusEncoder::new(cfg.sample_rate as i32, cfg.channels as usize, app)?;
        inner.bitrate_bps = cfg.bitrate_bps as i32;
        inner.use_inband_fec = cfg.fec;
        inner.packet_loss_perc = if cfg.fec { 10 } else { 0 };
        let frame = cfg.samples_per_frame();
        let channels = cfg.channels as usize;
        Ok(Self { inner, frame, channels, scratch: vec![0.0; frame * channels], out: vec![0; MAX_PACKET] })
    }

    /// Encode exactly one interleaved PCM16 frame.
    pub fn encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>, CodecError> {
        let want = self.frame * self.channels;
        if pcm.len() != want {
            return Err(CodecError::FrameLen { got: pcm.len(), want });
        }
        for (d, &s) in self.scratch.iter_mut().zip(pcm) {
            *d = s as f32 / 32768.0;
        }
        let n = self.inner.encode(&self.scratch, self.frame, &mut self.out)?;
        Ok(self.out[..n].to_vec())
    }
}

pub struct OpusDecoder {
    inner: rusty_opus::OpusDecoder,
    frame: usize,
    scratch: Vec<f32>,
}

impl OpusDecoder {
    pub fn new(cfg: &AudioConfig) -> Result<Self, CodecError> {
        let inner = rusty_opus::OpusDecoder::new(cfg.sample_rate as i32, cfg.channels as usize)?;
        let frame = cfg.samples_per_frame();
        Ok(Self { inner, frame, scratch: vec![0.0; frame * cfg.channels as usize] })
    }

    /// Decode one frame; `None` runs packet-loss concealment.
    pub fn decode(&mut self, packet: Option<&[u8]>) -> Result<Vec<i16>, CodecError> {
        self.inner.decode(packet.unwrap_or(&[]), self.frame, &mut self.scratch)?;
        Ok(self.scratch.iter().map(|&x| (x * 32768.0).clamp(-32768.0, 32767.0) as i16).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioConfig, LatencyMode};

    fn sine_frames(cfg: &AudioConfig, frames: usize) -> Vec<Vec<i16>> {
        let n = cfg.samples_per_frame();
        (0..frames)
            .map(|f| {
                (0..n * 2)
                    .map(|i| {
                        let t = (f * n + i / 2) as f32 / 48000.0;
                        ((t * 1000.0 * std::f32::consts::TAU).sin() * 12000.0) as i16
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn codec_roundtrip_sine_snr() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut enc = OpusEncoder::new(&cfg).unwrap();
        let mut dec = OpusDecoder::new(&cfg).unwrap();
        let input: Vec<i16> = sine_frames(&cfg, 100).concat();
        let mut output = Vec::new();
        for frame in input.chunks(cfg.samples_per_frame() * 2) {
            let pkt = enc.encode(frame).unwrap();
            output.extend(dec.decode(Some(&pkt)).unwrap());
        }
        // left channel only, find codec delay by cross-correlation (0..=480 samples)
        let l_in: Vec<f64> = input.iter().step_by(2).map(|&x| x as f64).collect();
        let l_out: Vec<f64> = output.iter().step_by(2).map(|&x| x as f64).collect();
        let skip = 5 * 480;
        let len = 80 * 480;
        let best = (0..=480)
            .max_by_key(|&d| {
                let c: f64 = (0..len).map(|i| l_in[skip + i] * l_out[skip + i + d]).sum();
                c as i64
            })
            .unwrap();
        let (mut sig, mut err) = (0.0, 0.0);
        for i in 0..len {
            let a = l_in[skip + i];
            let b = l_out[skip + i + best];
            sig += a * a;
            err += (a - b) * (a - b);
        }
        let snr = 10.0 * (sig / err).log10();
        assert!(snr >= 20.0, "snr {snr:.1} dB at delay {best}");
    }

    #[test]
    fn codec_rejects_wrong_frame_len() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut enc = OpusEncoder::new(&cfg).unwrap();
        assert!(enc.encode(&[0i16; 100]).is_err());
    }

    #[test]
    fn decoder_plc_returns_full_frame() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut dec = OpusDecoder::new(&cfg).unwrap();
        assert_eq!(dec.decode(None).unwrap().len(), 960);
    }

    #[test]
    fn decoder_rejects_garbage_without_panic() {
        let cfg = AudioConfig::for_mode(LatencyMode::Balanced);
        let mut dec = OpusDecoder::new(&cfg).unwrap();
        assert!(dec.decode(Some(&[0xFF, 0x03])).is_err());
    }
}
