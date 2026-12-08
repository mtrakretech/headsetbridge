# Phase 0 spike results (2026-12-08)

Device: POCO X4 GT (22041216G), Android 14, HyperOS. PC: Ubuntu 26.04, PipeWire 1.6.2, Rapoo USB headset.
Link: home Wi-Fi router (phone 192.168.1.3 → PC 192.168.1.4 over Ethernet). Raw PCM16 48 kHz stereo over UDP.

## Capture + network latency (click written on phone → click sample arrives at PC)

Samples (ms): 368.0, 28.7, 36.0, 217.9, 38.2, 201.8, 23.2, 18.5, 64.4, 44.4; 5 clicks not found.

- Bimodal: 7 of 10 detected clicks at 18–64 ms (median ~36 ms); 3 outliers at 200–370 ms.
- The outliers and misses come from the test itself: each tap creates a fresh low-latency AudioTrack whose
  start-up time varies, and the marker is sent at play(), not when sound reaches the mixer.
- Network: 37,941 packets, **0 lost**; inter-arrival jitter p50 9.7 ms, p99 ~16 ms (occasional 40 ms spikes).
  p50 ≈ 10 ms means AudioRecord hands over audio in **20 ms bursts** (two 10 ms frames at once).
- Owner reports reels play correctly in the headset.

## Estimated end-to-end (real app)

capture+network ~36 ms + PC side (jitter buffer ≥ 20 ms, which the 20 ms capture bursts require anyway,
+ ring 15 ms + PipeWire quantum ~5 ms) ≈ **75–80 ms**.

## Decision: GO (60–100 ms band → proceed, target relaxed to 100 ms)

Follow-ups: lower the desktop ring target (15 → 8 ms); measure with a pre-warmed AudioTrack (the Task 10
latency button keeps one track open); USB-tethering measurement moves to Phase 2 (path preference),
since it needs the owner to change the PC's network setup.
