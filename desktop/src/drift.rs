//! Keeps the PipeWire ring buffer at its target fill by resampling by at most ±0.2 %,
//! absorbing clock drift between the phone and the PC sound card.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Adjustable, Async, FixedAsync, PolynomialDegree, Resampler};

/// Proportional gain: relative ratio change per ms of fill error.
const KP: f64 = 0.001;
const MAX_DEV: f64 = 0.002;

pub struct DriftCorrector {
    resampler: Async<f32>,
    channels: usize,
    chunk: usize,
    ratio: f64,
    scratch: Vec<f32>,
}

impl DriftCorrector {
    /// `chunk_frames` = samples per channel in each `process` input (one codec frame).
    pub fn new(_sample_rate: u32, channels: u8, chunk_frames: usize) -> Self {
        let channels = channels as usize;
        let resampler = Async::<f32>::new_poly(1.0, 1.01, PolynomialDegree::Septic, chunk_frames, channels, FixedAsync::Input)
            .expect("valid resampler parameters");
        Self { resampler, channels, chunk: chunk_frames, ratio: 1.0, scratch: vec![0.0; chunk_frames * channels] }
    }

    /// Current output/input ratio.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Resamples one interleaved frame, nudging the ratio toward `target_ms` ring fill.
    pub fn process(&mut self, input: &[i16], ring_fill_ms: f32, target_ms: f32) -> Vec<i16> {
        debug_assert_eq!(input.len(), self.chunk * self.channels);
        let err = (ring_fill_ms - target_ms) as f64;
        self.ratio = (1.0 - KP * err).clamp(1.0 - MAX_DEV, 1.0 + MAX_DEV);
        let _ = self.resampler.set_resample_ratio_relative(self.ratio, true);
        for (d, &s) in self.scratch.iter_mut().zip(input) {
            *d = s as f32 / 32768.0;
        }
        let adapter = InterleavedSlice::new(&self.scratch[..], self.channels, self.chunk).expect("frame size");
        match self.resampler.process(&adapter, None) {
            Ok(out) => out.take_data().into_iter().map(|x| (x * 32768.0).clamp(-32768.0, 32767.0) as i16).collect(),
            Err(_) => input.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, offset: usize) -> Vec<i16> {
        (0..frames * 2).map(|i| ((((offset + i / 2) as f32) * 0.05).sin() * 8000.0) as i16).collect()
    }

    /// Producer pushes one corrected 10 ms frame per tick; consumer drains exactly 480.
    /// Returns (fill error in ms after `ticks`, max |ratio - 1| observed).
    fn simulate(start_error_ms: f32, ticks: usize) -> (f32, f64) {
        let mut dc = DriftCorrector::new(48000, 2, 480);
        let target_ms = 30.0f32;
        let mut fill_frames = ((target_ms + start_error_ms) * 48.0) as i64;
        let mut max_dev = 0.0f64;
        for t in 0..ticks {
            let fill_ms = fill_frames as f32 / 48.0;
            let out = dc.process(&tone(480, t * 480), fill_ms, target_ms);
            max_dev = max_dev.max((dc.ratio() - 1.0).abs());
            fill_frames += (out.len() / 2) as i64;
            fill_frames -= 480;
        }
        ((fill_frames as f32 / 48.0 - target_ms).abs(), max_dev)
    }

    #[test]
    fn drift_corrector_converges() {
        let (err, _) = simulate(10.0, 500);
        assert!(err < 2.0, "still {err:.2} ms off after 5 s");
    }

    #[test]
    fn drift_corrector_ratio_capped() {
        let (_, dev) = simulate(200.0, 300);
        assert!(dev <= 0.002 + 1e-9, "ratio deviated by {dev}");
        let (_, dev) = simulate(-25.0, 300);
        assert!(dev <= 0.002 + 1e-9, "ratio deviated by {dev}");
    }

    #[test]
    fn drift_corrector_passes_audio_through_at_target() {
        let mut dc = DriftCorrector::new(48000, 2, 480);
        let mut total = 0;
        for t in 0..100 {
            total += dc.process(&tone(480, t * 480), 30.0, 30.0).len();
        }
        let expected = 100 * 960;
        assert!((total as i64 - expected as i64).abs() <= 2 * 64, "{total} vs {expected}");
    }
}
