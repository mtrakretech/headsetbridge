use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum LatencyMode {
    Low,
    Balanced,
    Stable,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u8,
    pub frame_ms: u8,
    pub bitrate_bps: u32,
    pub fec: bool,
}

impl AudioConfig {
    pub fn for_mode(m: LatencyMode) -> AudioConfig {
        let base = AudioConfig { sample_rate: 48000, channels: 2, frame_ms: 10, bitrate_bps: 160_000, fec: false };
        match m {
            LatencyMode::Low => AudioConfig { frame_ms: 5, ..base },
            LatencyMode::Balanced => base,
            LatencyMode::Stable => AudioConfig { bitrate_bps: 128_000, fec: true, ..base },
        }
    }

    /// Samples per channel in one frame.
    pub fn samples_per_frame(&self) -> usize {
        self.sample_rate as usize * self.frame_ms as usize / 1000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn for_mode_values() {
        assert_eq!(AudioConfig::for_mode(LatencyMode::Low), AudioConfig { sample_rate: 48000, channels: 2, frame_ms: 5, bitrate_bps: 160_000, fec: false });
        assert_eq!(
            AudioConfig::for_mode(LatencyMode::Balanced),
            AudioConfig { sample_rate: 48000, channels: 2, frame_ms: 10, bitrate_bps: 160_000, fec: false }
        );
        assert_eq!(AudioConfig::for_mode(LatencyMode::Stable), AudioConfig { sample_rate: 48000, channels: 2, frame_ms: 10, bitrate_bps: 128_000, fec: true });
        assert_eq!(AudioConfig::for_mode(LatencyMode::Balanced).samples_per_frame(), 480);
        assert_eq!(AudioConfig::for_mode(LatencyMode::Low).samples_per_frame(), 240);
    }
}
