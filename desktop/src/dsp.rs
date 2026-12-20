//! Per-phone sound shaping on the PC: a 10-band equalizer with presets and a volume
//! normalizer that evens out quiet and loud sources. Both work on interleaved 16-bit PCM
//! right before it is handed to the output, and cost nothing when switched off.

/// Centre frequencies of the 10 bands, Hz.
pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// Band gain range, dB.
pub const MAX_DB: f32 = 12.0;

/// (name, gains in dB per band).
pub const PRESETS: [(&str, [f32; 10]); 8] = [
    ("Flat", [0.0; 10]),
    ("Bass boost", [7.0, 6.0, 4.5, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Voice", [-4.0, -3.0, -1.0, 1.0, 3.0, 4.0, 4.0, 3.0, 1.0, -1.0]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 4.0, 5.5, 6.0]),
    ("Movies", [4.0, 3.0, 1.0, 0.0, 0.0, 2.0, 3.0, 2.0, 2.0, 1.0]),
    ("Music", [3.0, 2.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0]),
    ("Night (soft bass)", [-6.0, -5.0, -3.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, -2.0]),
    ("Gaming", [3.0, 2.0, 0.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0]),
];

/// What the user picked for one phone.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    pub eq_on: bool,
    /// Preset name, or "Custom" after moving a band.
    pub preset: String,
    pub gains: [f32; 10],
    pub normalize: bool,
    /// Output device (PipeWire node name / Windows device name); empty = system default.
    pub output: String,
}

impl Default for SoundSettings {
    fn default() -> Self {
        SoundSettings { eq_on: false, preset: "Flat".into(), gains: [0.0; 10], normalize: false, output: String::new() }
    }
}

impl SoundSettings {
    /// True when processing changes nothing (skip it entirely).
    pub fn is_neutral(&self) -> bool {
        !self.normalize && (!self.eq_on || self.gains.iter().all(|g| g.abs() < 0.05))
    }
}

#[cfg(test)]
pub fn preset(name: &str) -> Option<[f32; 10]> {
    PRESETS.iter().find(|p| p.0 == name).map(|p| p.1)
}

/// One RBJ peaking (or shelf at the ends) biquad, per channel state.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Biquad {
    fn new(kind: Kind, f0: f32, db: f32, rate: f32) -> Biquad {
        let a = 10f32.powf(db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * f0.min(rate * 0.45) / rate;
        let (sin, cos) = w0.sin_cos();
        let q = 1.1;
        let alpha = sin / (2.0 * q);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            Kind::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            Kind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - s),
                    (a + 1.0) + (a - 1.0) * cos + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - s,
                )
            }
            Kind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - s),
                    (a + 1.0) - (a - 1.0) * cos + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - s,
                )
            }
        };
        Biquad { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

/// The equalizer + normalizer for one stream.
pub struct Processor {
    rate: f32,
    channels: usize,
    settings: SoundSettings,
    filters: Vec<Biquad>,
    /// Per filter, per channel: (x1, x2, y1, y2).
    state: Vec<[f32; 4]>,
    /// Normalizer: slow loudness estimate (mean square) and the applied gain.
    ms: f32,
    gain: f32,
}

/// Loudness the normalizer aims for (RMS, full scale = 1).
const TARGET_RMS: f32 = 0.12;

impl Processor {
    pub fn new(rate: u32, channels: usize, settings: SoundSettings) -> Processor {
        let mut p = Processor {
            rate: rate as f32,
            channels,
            settings: SoundSettings::default(),
            filters: Vec::new(),
            state: Vec::new(),
            ms: TARGET_RMS * TARGET_RMS,
            gain: 1.0,
        };
        p.set(settings);
        p
    }

    /// Applies new settings; filter memory is kept where the layout allows, so no click.
    pub fn set(&mut self, s: SoundSettings) {
        if s == self.settings && !self.filters.is_empty() {
            return;
        }
        self.filters = BANDS
            .iter()
            .enumerate()
            .filter(|(i, _)| s.eq_on && s.gains[*i].abs() >= 0.05)
            .map(|(i, f)| {
                let kind = match i {
                    0 => Kind::LowShelf,
                    9 => Kind::HighShelf,
                    _ => Kind::Peak,
                };
                Biquad::new(kind, *f, s.gains[i].clamp(-MAX_DB, MAX_DB), self.rate)
            })
            .collect();
        self.state.resize(self.filters.len() * self.channels, [0.0; 4]);
        if !s.normalize {
            self.gain = 1.0;
        }
        self.settings = s;
    }

    /// Processes interleaved PCM in place.
    pub fn process(&mut self, pcm: &mut [i16]) {
        if self.settings.is_neutral() {
            return;
        }
        let ch = self.channels;
        // Normalizer: follow loudness over ~1.5 s, move the gain gently, never above 4x.
        let k = 1.0 / (self.rate * 1.5);
        for frame in pcm.chunks_exact_mut(ch) {
            let mut energy = 0.0;
            for (c, s) in frame.iter_mut().enumerate() {
                let mut x = *s as f32 / 32768.0;
                for (fi, f) in self.filters.iter().enumerate() {
                    let st = &mut self.state[fi * ch + c];
                    let y = f.b0 * x + f.b1 * st[0] + f.b2 * st[1] - f.a1 * st[2] - f.a2 * st[3];
                    st[1] = st[0];
                    st[0] = x;
                    st[3] = st[2];
                    st[2] = y;
                    x = y;
                }
                energy += x * x;
                if self.settings.normalize {
                    x *= self.gain;
                }
                *s = (soft_clip(x) * 32767.0) as i16;
            }
            if self.settings.normalize {
                self.ms += (energy / ch as f32 - self.ms) * k;
                // Silence (below -60 dBFS) leaves the gain alone, so pauses don't pump.
                if self.ms > 1e-6 {
                    let want = (TARGET_RMS / self.ms.sqrt()).clamp(0.25, 4.0);
                    self.gain += (want - self.gain) * k * 6.0;
                }
            }
        }
    }
}

/// Leaves everything below 0.8 untouched and rounds peaks off smoothly towards 1.0, so a
/// strong boost saturates gently instead of cracking.
fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        return x;
    }
    let over = (a - KNEE) / (1.0 - KNEE);
    (KNEE + (1.0 - KNEE) * over.tanh()).copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, amp: f32, secs: f32) -> Vec<i16> {
        let n = (48_000.0 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = ((i as f32 * freq * std::f32::consts::TAU / 48_000.0).sin() * amp * 32767.0) as i16;
                [v, v]
            })
            .collect()
    }

    fn rms(pcm: &[i16]) -> f32 {
        let tail = &pcm[pcm.len() / 2..];
        (tail.iter().map(|s| (*s as f32 / 32768.0).powi(2)).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn flat_and_off_change_nothing() {
        let input = tone(440.0, 0.3, 0.2);
        let mut p = Processor::new(48_000, 2, SoundSettings::default());
        let mut out = input.clone();
        p.process(&mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn bass_boost_raises_bass_not_treble() {
        let s = SoundSettings { eq_on: true, preset: "Bass boost".into(), gains: preset("Bass boost").unwrap(), ..Default::default() };
        let (mut low, mut high) = (tone(50.0, 0.1, 0.5), tone(8000.0, 0.1, 0.5));
        let (l0, h0) = (rms(&low), rms(&high));
        Processor::new(48_000, 2, s.clone()).process(&mut low);
        Processor::new(48_000, 2, s).process(&mut high);
        assert!(rms(&low) / l0 > 1.4, "bass louder: {} → {}", l0, rms(&low));
        assert!(rms(&high) / h0 < 1.1, "treble not boosted: {} → {}", h0, rms(&high));
    }

    #[test]
    fn normalizer_lifts_quiet_and_tames_loud() {
        let s = SoundSettings { normalize: true, ..Default::default() };
        let mut quiet = tone(440.0, 0.02, 8.0);
        let mut loud = tone(440.0, 0.9, 8.0);
        Processor::new(48_000, 2, s.clone()).process(&mut quiet);
        Processor::new(48_000, 2, s).process(&mut loud);
        assert!(rms(&quiet) > 0.04, "quiet lifted: {}", rms(&quiet));
        assert!(rms(&loud) < 0.4, "loud brought down: {}", rms(&loud));
    }

    #[test]
    fn soft_clip_is_transparent_below_the_knee() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.8), -0.8);
        assert!(soft_clip(3.0) <= 1.0 && soft_clip(3.0) > 0.95);
        assert!(soft_clip(0.9) < 0.9 && soft_clip(0.9) > 0.85, "rounded, not cut");
        assert!(soft_clip(-3.0) >= -1.0);
    }

    #[test]
    fn never_clips_into_garbage() {
        let s = SoundSettings { eq_on: true, gains: [MAX_DB; 10], normalize: true, ..Default::default() };
        let mut x = tone(100.0, 1.0, 1.0);
        Processor::new(48_000, 2, s).process(&mut x);
        assert!(x.iter().all(|v| v.unsigned_abs() <= 32767));
    }
}
