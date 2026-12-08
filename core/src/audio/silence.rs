//! Silence gate: stop sending after a hold window of digital silence.

pub struct SilenceGate {
    hold_samples: u64,
    since_sound: u64,
}

impl SilenceGate {
    pub fn new(sample_rate: u32, hold_ms: u32) -> Self {
        let hold_samples = sample_rate as u64 * hold_ms as u64 / 1000;
        // Start closed: nothing is sent until the first non-silent sample.
        Self { hold_samples, since_sound: u64::MAX }
    }

    /// True while audio is non-silent or within the hold window after the last sound.
    /// `pcm` is interleaved stereo.
    pub fn should_send(&mut self, pcm: &[i16]) -> bool {
        if pcm.iter().any(|&s| s != 0) {
            self.since_sound = 0;
            return true;
        }
        self.since_sound = self.since_sound.saturating_add(pcm.len() as u64 / 2);
        self.since_sound <= self.hold_samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 960; // 10 ms stereo @ 48 kHz

    #[test]
    fn silence_gate_holds_then_stops() {
        let mut g = SilenceGate::new(48000, 1000);
        let mut loud = vec![0i16; N];
        loud[10] = 500;
        assert!(g.should_send(&loud));
        let zero = vec![0i16; N];
        // 100 silent frames = 1000 ms: still within hold window
        for i in 0..100 {
            assert!(g.should_send(&zero), "frame {i} should still send");
        }
        assert!(!g.should_send(&zero));
        assert!(!g.should_send(&zero));
    }

    #[test]
    fn silence_gate_resumes_immediately() {
        let mut g = SilenceGate::new(48000, 1000);
        let zero = vec![0i16; N];
        for _ in 0..200 {
            g.should_send(&zero);
        }
        assert!(!g.should_send(&zero));
        let mut loud = vec![0i16; N];
        loud[0] = 1;
        assert!(g.should_send(&loud));
    }

    #[test]
    fn silence_gate_starts_closed() {
        let mut g = SilenceGate::new(48000, 1000);
        assert!(!g.should_send(&vec![0i16; N]));
    }
}
