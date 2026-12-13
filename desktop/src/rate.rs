//! Sample-rate and channel conversion for Windows audio. WASAPI shared mode only accepts the
//! device's own mix format (often 44.1 kHz, or 6/8 channels on gaming headsets), so streams
//! are opened in that format and the phone's 48 kHz stereo is converted on the fly.
//! Linear interpolation: cheap and clean enough for speech and music at these ratios.
#![cfg_attr(not(windows), allow(dead_code))]

/// Maps a frame of `src` channels to `dst` channels: mono is copied everywhere, stereo goes
/// to front left/right (and the rest stays silent), extra channels are dropped.
pub fn map_channels(frame: &[f32], out: &mut [f32]) {
    match frame.len() {
        0 => out.fill(0.0),
        1 => out.fill(frame[0]),
        _ => {
            if out.len() == 1 {
                out[0] = (frame[0] + frame[1]) * 0.5;
            } else {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = if i < 2 { frame[i] } else { 0.0 };
                }
            }
        }
    }
}

/// Pull-side converter for playback: turns `in_ch`-channel frames at `in_rate` into
/// `out_ch`-channel frames at `out_rate`.
pub struct Upsampler {
    in_ch: usize,
    step: f64,
    frac: f64,
    a: Vec<f32>,
    b: Vec<f32>,
}

impl Upsampler {
    pub fn new(in_rate: u32, in_ch: usize, out_rate: u32) -> Self {
        Self { in_ch, step: in_rate as f64 / out_rate as f64, frac: 1.0, a: vec![0.0; in_ch], b: vec![0.0; in_ch] }
    }

    /// How many input frames the next `out_frames` output frames will consume.
    pub fn needed(&self, out_frames: usize) -> usize {
        let mut f = self.frac;
        let mut n = 0;
        for _ in 0..out_frames {
            while f >= 1.0 {
                f -= 1.0;
                n += 1;
            }
            f += self.step;
        }
        n
    }

    /// Fills `out` (interleaved, `out_ch` channels) from `input` (interleaved, `in_ch`
    /// channels, i16). Missing input is treated as silence.
    pub fn process(&mut self, input: &[i16], out: &mut [f32], out_ch: usize) {
        let mut frames = input.chunks_exact(self.in_ch);
        let mut mixed = vec![0.0f32; self.in_ch];
        for o in out.chunks_exact_mut(out_ch) {
            while self.frac >= 1.0 {
                self.frac -= 1.0;
                std::mem::swap(&mut self.a, &mut self.b);
                match frames.next() {
                    Some(f) => {
                        for (d, &s) in self.b.iter_mut().zip(f) {
                            *d = s as f32 / 32768.0;
                        }
                    }
                    None => self.b.fill(0.0),
                }
            }
            let t = self.frac as f32;
            for (m, (a, b)) in mixed.iter_mut().zip(self.a.iter().zip(&self.b)) {
                *m = a + (b - a) * t;
            }
            map_channels(&mixed, o);
            self.frac += self.step;
        }
    }
}

/// Push-side converter for capture: takes device frames (any rate/channels, f32) and emits
/// `out_ch`-channel i16 samples at `out_rate`.
pub struct Downsampler {
    step: f64,
    t: f64,
    a: Vec<f32>,
    cur: Vec<f32>,
}

impl Downsampler {
    pub fn new(in_rate: u32, out_rate: u32, out_ch: usize) -> Self {
        Self { step: in_rate as f64 / out_rate as f64, t: 0.0, a: vec![0.0; out_ch], cur: vec![0.0; out_ch] }
    }

    pub fn push(&mut self, frame: &[f32], mut emit: impl FnMut(i16)) {
        map_channels(frame, &mut self.cur);
        while self.t < 1.0 {
            let t = self.t as f32;
            for (a, b) in self.a.iter().zip(&self.cur) {
                emit(((a + (b - a) * t).clamp(-1.0, 1.0) * 32767.0) as i16);
            }
            self.t += self.step;
        }
        self.t -= 1.0;
        std::mem::swap(&mut self.a, &mut self.cur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_passes_samples_through() {
        let mut u = Upsampler::new(48_000, 2, 48_000);
        let input: Vec<i16> = (0..20).map(|i| i * 100).collect();
        assert_eq!(u.needed(10), 10);
        let mut out = vec![0.0; 20];
        u.process(&input, &mut out, 2);
        // One frame of latency from the interpolation pair.
        assert!((out[2] * 32768.0 - 0.0).abs() < 1.0);
        assert!((out[4] * 32768.0 - 200.0).abs() < 1.0);
    }

    #[test]
    fn upsample_48k_to_44k1_uses_fewer_input_frames() {
        let u = Upsampler::new(48_000, 2, 44_100);
        let n = u.needed(441);
        assert!((478..=482).contains(&n), "{n}");
    }

    #[test]
    fn stereo_to_7_1_fills_front_only() {
        let mut out = [9.0; 8];
        map_channels(&[0.5, -0.5], &mut out);
        assert_eq!(out, [0.5, -0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn surround_capture_downmixes_to_stereo_at_48k() {
        let mut d = Downsampler::new(44_100, 48_000, 2);
        let mut got = Vec::new();
        for _ in 0..441 {
            d.push(&[0.25, 0.25, 0.9, 0.9, 0.9, 0.9], |s| got.push(s));
        }
        let frames = got.len() / 2;
        assert!((479..=481).contains(&frames), "{frames}");
        assert!(got[got.len() - 1] > 8000 && got[got.len() - 1] < 8300);
    }
}
