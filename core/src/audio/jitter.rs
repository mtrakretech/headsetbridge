//! Adaptive jitter buffer: reorders packets, conceals losses, and keeps latency near a
//! target that follows measured network jitter.

use crate::proto::AudioPacket;
use bytes::Bytes;
use std::collections::BTreeMap;

/// Result of one playout tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pop {
    /// Next encoded frame to decode.
    Frame(Bytes),
    /// Frame is lost or we are stretching for clock drift: run packet-loss concealment.
    Missing,
    /// Nothing to play: output silence while the buffer refills to its target.
    Underrun,
}

const SUSTAIN_US: u64 = 500_000;
/// Window for the fastest recent transit (the "no queueing" baseline). Two halves so clock
/// drift between phone and PC can't make the baseline stale.
const BASE_BLOCK_US: u64 = 2_000_000;
/// How long a delay spike keeps the target raised before it starts to relax.
const PEAK_HOLD_US: u64 = 8_000_000;

pub struct JitterBuffer {
    frame_ms: u32,
    min_target_ms: u32,
    max_target_ms: u32,
    frames: BTreeMap<u32, Bytes>,
    next_seq: Option<u32>,
    playing: bool,
    /// EWMA of |transit difference| in microseconds (RFC 3550 style, gain 1/16).
    jitter_us: f64,
    last_transit: Option<i64>,
    high_since: Option<u64>,
    low_since: Option<u64>,
    /// Fastest transit in the current and previous block (us), and when the block began.
    base_cur: Option<i64>,
    base_prev: Option<i64>,
    block_start: u64,
    /// Largest recent queueing delay over the baseline (us). Wi-Fi power save and
    /// retransmits deliver audio in bursts 50-300 ms apart; the mean jitter hides that,
    /// so the target also covers the worst recent spike.
    peak_us: f64,
    peak_at: u64,
}

impl JitterBuffer {
    pub fn new(frame_ms: u8, min_target_ms: u32, max_target_ms: u32) -> Self {
        Self {
            frame_ms: frame_ms as u32,
            min_target_ms,
            max_target_ms,
            frames: BTreeMap::new(),
            next_seq: None,
            playing: false,
            jitter_us: 0.0,
            last_transit: None,
            high_since: None,
            low_since: None,
            base_cur: None,
            base_prev: None,
            block_start: 0,
            peak_us: 0.0,
            peak_at: 0,
        }
    }

    fn track_spike(&mut self, transit: i64, arrival_us: u64) {
        if self.base_cur.is_none() || arrival_us.saturating_sub(self.block_start) >= BASE_BLOCK_US {
            self.base_prev = self.base_cur;
            self.base_cur = None;
            self.block_start = arrival_us;
        }
        let cur = self.base_cur.map_or(transit, |b| b.min(transit));
        self.base_cur = Some(cur);
        let base = self.base_prev.map_or(cur, |p| p.min(cur));
        let delay = (transit - base).max(0) as f64;
        if delay >= self.peak_us {
            self.peak_us = delay;
            self.peak_at = arrival_us;
        } else if arrival_us.saturating_sub(self.peak_at) > PEAK_HOLD_US {
            // Relax slowly (about halving every ~2 s at 100 packets/s).
            self.peak_us -= (self.peak_us - delay) / 256.0;
        }
    }

    pub fn push(&mut self, pkt: AudioPacket, arrival_us: u64) {
        let transit = arrival_us as i64 - pkt.capture_ts_us as i64;
        if let Some(prev) = self.last_transit {
            let d = (transit - prev).unsigned_abs() as f64;
            self.jitter_us += (d - self.jitter_us) / 16.0;
        }
        self.last_transit = Some(transit);
        self.track_spike(transit, arrival_us);
        if let Some(next) = self.next_seq {
            if pkt.seq < next {
                return; // too late, already played or skipped
            }
        }
        self.frames.insert(pkt.seq, pkt.payload);
    }

    pub fn target_ms(&self) -> u32 {
        let mean = 3.0 * self.jitter_us / 1000.0;
        let spike = self.peak_us / 1000.0;
        let t = mean.max(spike) + self.frame_ms as f64;
        (t.round() as u32).clamp(self.min_target_ms, self.max_target_ms)
    }

    /// Buffered span from the next frame to play up to the newest frame received.
    pub fn depth_ms(&self) -> u32 {
        let Some((&last, _)) = self.frames.last_key_value() else { return 0 };
        let first = match self.next_seq {
            Some(n) if self.playing => n,
            _ => *self.frames.first_key_value().unwrap().0,
        };
        if last < first {
            return 0;
        }
        (last - first + 1) * self.frame_ms
    }

    fn depth_ms_from(&self, first: u32) -> u32 {
        match self.frames.last_key_value() {
            Some((&last, _)) if last >= first => (last - first + 1) * self.frame_ms,
            _ => 0,
        }
    }

    pub fn pop(&mut self, now_us: u64) -> Pop {
        if !self.playing {
            if self.frames.is_empty() || self.depth_ms() < self.target_ms() {
                return Pop::Underrun;
            }
            self.playing = true;
            self.next_seq = Some(*self.frames.first_key_value().unwrap().0);
            self.high_since = None;
            self.low_since = None;
        }
        if self.frames.is_empty() {
            self.playing = false;
            self.last_transit = None;
            return Pop::Underrun;
        }

        let mut depth = self.depth_ms();
        let target = self.target_ms();
        let mut next = self.next_seq.unwrap();

        // Way past the largest target (output stalled, or a burst after Wi-Fi power save):
        // jump straight back to target instead of shedding one frame every 500 ms.
        if depth > self.max_target_ms + 2 * self.frame_ms {
            let last = *self.frames.last_key_value().unwrap().0;
            let keep = (target / self.frame_ms).max(1);
            next = last + 1 - keep;
            self.frames = self.frames.split_off(&next);
            self.high_since = None;
            self.low_since = None;
            depth = self.depth_ms_from(next);
        }

        // Sender clock slower than ours: buffer drains. Conceal one frame without advancing.
        if sustained(&mut self.low_since, depth < target, now_us) {
            return Pop::Missing;
        }
        // Sender clock faster (or jitter calmed down): drop the oldest frame to cut latency.
        if sustained(&mut self.high_since, depth > target + 2 * self.frame_ms, now_us) {
            self.frames.remove(&next);
            next += 1;
        }

        self.next_seq = Some(next + 1);
        match self.frames.remove(&next) {
            Some(f) => Pop::Frame(f),
            None => Pop::Missing,
        }
    }
}

/// Returns true once `cond` has held for SUSTAIN_US, then restarts the timer.
fn sustained(since: &mut Option<u64>, cond: bool, now_us: u64) -> bool {
    if !cond {
        *since = None;
        return false;
    }
    let start = *since.get_or_insert(now_us);
    if now_us.saturating_sub(start) >= SUSTAIN_US {
        *since = None;
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::AudioPacket;
    use bytes::Bytes;

    const F: u64 = 10_000; // 10 ms in us

    fn pkt(seq: u32) -> AudioPacket {
        AudioPacket { seq, capture_ts_us: seq as u64 * F, payload: Bytes::from(seq.to_be_bytes().to_vec()) }
    }

    fn seq_of(p: &Pop) -> Option<u32> {
        match p {
            Pop::Frame(b) => Some(u32::from_be_bytes(b[..4].try_into().unwrap())),
            _ => None,
        }
    }

    /// Small deterministic PRNG so tests need no extra crates.
    struct Rng(u64);
    impl Rng {
        fn next_f64(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn balanced() -> JitterBuffer {
        JitterBuffer::new(10, 20, 60)
    }

    /// Fill to target then return the buffer, packets 0..n pushed in order at 10 ms spacing.
    #[test]
    fn in_order_playout() {
        let mut jb = balanced();
        for s in 0..3 {
            jb.push(pkt(s), s as u64 * F);
        }
        let mut now = 2 * F;
        let mut got = vec![];
        for s in 3..10u32 {
            got.push(seq_of(&jb.pop(now)));
            jb.push(pkt(s), now + F);
            now += F;
        }
        assert_eq!(got, vec![Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]);
    }

    #[test]
    fn reorder_within_window() {
        let mut jb = balanced();
        jb.push(pkt(1), 0);
        jb.push(pkt(3), 1);
        jb.push(pkt(2), 2);
        let got: Vec<_> = (0..3).map(|i| seq_of(&jb.pop(10 + i))).collect();
        assert_eq!(got, vec![Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn loss_yields_missing() {
        let mut jb = balanced();
        jb.push(pkt(1), 0);
        jb.push(pkt(3), 1);
        jb.push(pkt(4), 2);
        assert_eq!(seq_of(&jb.pop(10)), Some(1));
        assert!(matches!(jb.pop(11), Pop::Missing));
        assert_eq!(seq_of(&jb.pop(12)), Some(3));
    }

    #[test]
    fn late_packet_dropped() {
        let mut jb = balanced();
        for s in 1..=3 {
            jb.push(pkt(s), 0);
        }
        assert_eq!(seq_of(&jb.pop(1)), Some(1));
        assert_eq!(seq_of(&jb.pop(2)), Some(2));
        jb.push(pkt(1), 3); // late duplicate
        assert_eq!(seq_of(&jb.pop(4)), Some(3));
    }

    #[test]
    fn underrun_rebuffers() {
        let mut jb = balanced();
        jb.push(pkt(1), 0);
        jb.push(pkt(2), 0);
        assert_eq!(seq_of(&jb.pop(1)), Some(1));
        assert_eq!(seq_of(&jb.pop(2)), Some(2));
        assert!(matches!(jb.pop(3), Pop::Underrun));
        // resumes after a gap (e.g. silence gate): playout restarts at the new seq once target is met
        jb.push(pkt(500), 4);
        assert!(matches!(jb.pop(5), Pop::Underrun));
        jb.push(pkt(501), 6);
        assert_eq!(seq_of(&jb.pop(7)), Some(500));
    }

    fn run_with_jitter(jb: &mut JitterBuffer, rng: &mut Rng, frames: u32, amp_us: f64, start_seq: u32) {
        let mut arrivals: Vec<(u64, u32)> = (0..frames)
            .map(|i| {
                let s = start_seq + i;
                let base = s as u64 * F + 25_000;
                let j = (rng.next_f64() * 2.0 - 1.0) * amp_us;
                ((base as f64 + j) as u64, s)
            })
            .collect();
        arrivals.sort();
        let mut idx = 0;
        let mut now = start_seq as u64 * F + 25_000;
        let end = (start_seq + frames) as u64 * F + 25_000;
        while now < end {
            while idx < arrivals.len() && arrivals[idx].0 <= now {
                jb.push(pkt(arrivals[idx].1), arrivals[idx].0);
                idx += 1;
            }
            jb.pop(now);
            now += F;
        }
    }

    #[test]
    fn target_grows_with_jitter() {
        let mut jb = balanced();
        let mut rng = Rng(0x9E3779B97F4A7C15);
        run_with_jitter(&mut jb, &mut rng, 1000, 20_000.0, 0);
        assert!(jb.target_ms() >= 40, "target {}", jb.target_ms());
    }

    #[test]
    fn target_shrinks_when_stable() {
        let mut jb = balanced();
        let mut rng = Rng(0x9E3779B97F4A7C15);
        run_with_jitter(&mut jb, &mut rng, 1000, 20_000.0, 0);
        run_with_jitter(&mut jb, &mut rng, 3000, 0.0, 1000);
        assert_eq!(jb.target_ms(), 20);
    }

    /// Wi-Fi power save: packets arrive in bursts every 120 ms. After the first burst the
    /// buffer must stop cutting out (before this fix it underran on every burst).
    #[test]
    fn power_save_bursts_stop_cutting() {
        let mut jb = JitterBuffer::new(10, 30, 250);
        let burst = 120_000u64;
        let mut underruns_late = 0;
        let mut next = 0u32;
        for k in 0..6000u64 {
            let now = k * F;
            // A packet captured at seq*F arrives at the next burst boundary.
            loop {
                let cap = next as u64 * F;
                let arrival = (cap / burst + 1) * burst;
                if arrival > now {
                    break;
                }
                jb.push(pkt(next), arrival);
                next += 1;
            }
            let p = jb.pop(now);
            if k > 500 && matches!(p, Pop::Underrun | Pop::Missing) {
                underruns_late += 1;
            }
        }
        assert!(underruns_late <= 2, "{underruns_late} gaps after warm-up");
        assert!(jb.target_ms() <= 160, "target {}", jb.target_ms());
    }

    /// Occasional 150 ms stall (retransmit / channel scan) every 3 s on an otherwise clean
    /// link. The mean jitter barely moves, so only the spike tracker keeps audio unbroken.
    #[test]
    fn rare_stalls_do_not_cut_out_repeatedly() {
        let mut jb = JitterBuffer::new(10, 20, 250);
        let mut gaps_late = 0;
        let mut next = 0u32;
        for k in 0..3000u64 {
            let now = k * F;
            loop {
                let cap = next as u64 * F;
                let in_stall = cap % 3_000_000 >= 1_000_000 && cap % 3_000_000 < 1_150_000;
                let arrival = if in_stall { cap - cap % 3_000_000 + 1_150_000 } else { cap } + 2_000;
                if arrival > now {
                    break;
                }
                jb.push(pkt(next), arrival);
                next += 1;
            }
            let p = jb.pop(now);
            if k > 600 && matches!(p, Pop::Underrun | Pop::Missing) {
                gaps_late += 1;
            }
        }
        assert!(gaps_late <= 3, "{gaps_late} gaps after the first stall");
    }

    /// Sender clock runs at `ratio` x receiver clock for one simulated hour.
    fn drift_sim(ratio: f64) -> (u32, u32) {
        let mut jb = balanced();
        let hour_frames = 360_000u64;
        let mut next_seq = 0u32;
        let mut max_depth_after_warmup = 0;
        let mut underruns_after_warmup = 0;
        for k in 0..hour_frames {
            let now = k * F;
            // sender produced frames whose (receiver-time) arrival <= now
            loop {
                let arrival = (next_seq as f64 * F as f64 / ratio) as u64 + 5_000;
                if arrival > now {
                    break;
                }
                jb.push(pkt(next_seq), arrival);
                next_seq += 1;
            }
            let p = jb.pop(now);
            if k > 1000 {
                max_depth_after_warmup = max_depth_after_warmup.max(jb.depth_ms());
                if matches!(p, Pop::Underrun) {
                    underruns_after_warmup += 1;
                }
            }
        }
        (max_depth_after_warmup, underruns_after_warmup)
    }

    #[test]
    fn drift_keeps_latency_bounded() {
        let (max_depth, underruns) = drift_sim(1.001);
        assert!(max_depth <= 60 + 20, "depth grew to {max_depth} ms");
        assert!(underruns <= 1, "{underruns} underruns");
    }

    #[test]
    fn slow_sender_does_not_underrun_repeatedly() {
        let (_, underruns) = drift_sim(0.999);
        assert!(underruns <= 1, "{underruns} underruns");
    }

    /// Review fix 7: after a 2 s output stall the backlog is shed in one step, not over minutes.
    #[test]
    fn stall_backlog_resyncs_at_once() {
        let mut jb = balanced();
        for seq in 0..3 {
            jb.push(pkt(seq), seq as u64 * F);
        }
        assert!(seq_of(&jb.pop(30_000)).is_some());
        // Output stalls for 2 s while packets keep arriving.
        for seq in 3..203 {
            jb.push(pkt(seq), seq as u64 * F);
        }
        let p = jb.pop(2_030_000);
        assert!(seq_of(&p).unwrap() >= 200 - 6, "played stale frame {:?}", seq_of(&p));
        assert!(jb.depth_ms() <= jb.target_ms() + 20, "depth {} target {}", jb.depth_ms(), jb.target_ms());
        assert!(jb.frames.len() <= 10, "backlog kept: {}", jb.frames.len());
    }
}
