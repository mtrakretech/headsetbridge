//! Volume above 100% without harsh clipping: a peak limiter after the gain.
//!
//! Each frame (one sample per channel) is amplified; if the loudest channel would go past
//! the ceiling, the gain drops at once just enough to stay under it, then recovers slowly.
//! Quiet passages get the full boost and loud ones are held just under full scale, so a
//! 300% boost sounds louder instead of crackling.

/// Highest playback volume a phone can have on the PC (400%).
pub const MAX_VOLUME: f32 = 4.0;
/// Output never goes above this (about -0.5 dBFS).
const CEILING: f32 = 0.944 * 32767.0;
/// Time for the limiter to let go after a loud peak.
const RELEASE_MS: f32 = 120.0;

pub struct Limiter {
    channels: usize,
    /// Gain reduction now in effect, 0.0..=1.0 (1.0 = not limiting).
    reduction: f32,
    release_step: f32,
}

impl Limiter {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let frames = (RELEASE_MS / 1000.0 * sample_rate as f32).max(1.0);
        Self { channels: channels.max(1), reduction: 1.0, release_step: 1.0 / frames }
    }

    /// Clamps a volume from anywhere (UI, phone, saved settings) to the allowed range.
    pub fn clamp_volume(v: f32) -> f32 {
        if v.is_finite() { v.clamp(0.0, MAX_VOLUME) } else { 1.0 }
    }

    /// Applies `gain` to interleaved samples in place.
    pub fn process(&mut self, samples: &mut [i16], gain: f32) {
        let gain = Self::clamp_volume(gain);
        for frame in samples.chunks_mut(self.channels) {
            let peak = frame.iter().map(|s| (*s as f32).abs()).fold(0.0, f32::max) * gain;
            // Recover toward no reduction, but never let this frame exceed the ceiling.
            let mut r = (self.reduction + self.release_step).min(1.0);
            if peak * r > CEILING {
                r = CEILING / peak;
            }
            self.reduction = r;
            let g = gain * r;
            for s in frame.iter_mut() {
                *s = (*s as f32 * g).round().clamp(-32768.0, 32767.0) as i16;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amp: f32, n: usize) -> Vec<i16> {
        (0..n)
            .flat_map(|i| {
                let s = ((i as f32 * 0.05).sin() * amp) as i16;
                [s, s]
            })
            .collect()
    }

    fn peak(v: &[i16]) -> i32 {
        v.iter().map(|s| (*s as i32).abs()).max().unwrap()
    }

    #[test]
    fn unity_and_quiet_audio_are_untouched() {
        let mut l = Limiter::new(48000, 2);
        let src = sine(8000.0, 4800);
        let mut out = src.clone();
        l.process(&mut out, 1.0);
        assert_eq!(out, src);
    }

    #[test]
    fn boost_makes_quiet_audio_louder() {
        let mut l = Limiter::new(48000, 2);
        let mut out = sine(4000.0, 4800);
        l.process(&mut out, 3.0);
        assert!(peak(&out) > 11_000, "{}", peak(&out));
    }

    #[test]
    fn loud_audio_at_max_boost_never_clips() {
        let mut l = Limiter::new(48000, 2);
        let mut out = sine(30000.0, 48000);
        l.process(&mut out, MAX_VOLUME);
        assert!(peak(&out) as f32 <= CEILING + 1.0, "{}", peak(&out));
        assert!(peak(&out) as f32 > CEILING * 0.9, "still loud: {}", peak(&out));
    }

    #[test]
    fn bad_volumes_are_made_safe() {
        assert_eq!(Limiter::clamp_volume(f32::NAN), 1.0);
        assert_eq!(Limiter::clamp_volume(99.0), MAX_VOLUME);
        assert_eq!(Limiter::clamp_volume(-1.0), 0.0);
    }
}
