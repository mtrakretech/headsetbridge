# Phase 0 + 1 — Latency Spike and LAN MVP Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove phone audio capture latency on the POCO X4 GT (Phase 0), then ship a working LAN MVP: the Android app captures media audio and streams it encrypted over QUIC to the Linux desktop app, which plays it through the PC headset via PipeWire (Phase 1).

**Architecture:** A Rust workspace holds `hb-core` (protocol, Opus, jitter buffer, identity, pinned-key QUIC transport, sessions), `hb-core-ffi` (UniFFI + one raw JNI hot path for Android), and `hb-desktop` (egui app + PipeWire player). The Android app (Kotlin/Compose) captures with `AudioPlaybackCapture` in a `mediaProjection` foreground service and hands 10 ms PCM blocks to the core. The PC listens; the phone connects.

**Tech Stack:** Rust 2024 edition, tokio, quinn 0.11 (QUIC datagrams), rustls + rcgen (Ed25519 self-signed certs, pinned), rusty-opus 1.2 (pure-Rust Opus, cross-compiles to Android with no C toolchain), postcard + serde, pipewire 0.10, rtrb, rubato, eframe/egui 0.37, uniffi 0.33, cargo-ndk; Android: Kotlin, Jetpack Compose BOM 2026.09.00 + Material 3, minSdk 29.

**Spec:** `docs/superpowers/specs/2026-12-08-phone-audio-to-pc-headset-design.md`

## Global Constraints

- Audio format: 48 kHz, stereo, PCM16 at capture; Opus frames of 10 ms (5 ms in Low mode).
- Opus bitrate ~160 kbps stereo on LAN/USB; 64–96 kbps over relay (relay is a later phase).
- Audio frames travel as QUIC **unreliable datagrams** with sequence number + capture timestamp; control on a reliable QUIC stream.
- Latency targets: LAN ≤ 60 ms, USB ≤ 40 ms end-to-end. Go/no-go after Phase 0: ≤ 60 ms proceed; 60–100 ms proceed with relaxed 100 ms target; > 150 ms stop and rethink.
- Silence gating: digital silence for > ~1 s → stop sending audio frames (keep-alive only); resume instantly.
- End-to-end encryption on every path: TLS 1.3 with pinned per-device keys; unknown devices are rejected.
- Android: minSdk 29, capture usages `MEDIA`, `GAME`, `UNKNOWN` only; foreground service type `mediaProjection`; one consent per session.
- PC: PipeWire required; the output stream is named "Phone audio — <phone name>" and appears in GNOME's per-app volume.
- Battery: < ~4 %/hour streaming on the POCO X4 GT.
- No paid features, licensing or ads anywhere.
- Product name is a placeholder: use `HeadsetBridge` / `hb` / Android package `app.headsetbridge` so a rename is one search-and-replace.

## Review Focus

1. **Sender/receiver clock drift over long sessions** — after an hour, latency must stay at target (buffer does not grow or starve). → Task 4 test `drift_keeps_latency_bounded`; Task 8 drift correction.
2. **Network drop mid-stream (Wi-Fi off/on, PC reboot)** — phone keeps its MediaProjection and reconnects on its own when the PC is back; PC outputs silence, never a repeating buzz. → Task 6 test `sender_reconnects_after_receiver_restart`; Task 10 service behavior.
3. **An unpaired/unknown device connects** — it is rejected cleanly and the server keeps serving paired phones. → Task 5 test `unknown_client_rejected`, Task 6 test `server_survives_rejected_client`.
4. **Phone screen off / Doze for a long time** — capture and streaming continue without gaps. → Task 10 manual check step (10 min screen-off) with partial wake lock + high-perf Wi-Fi lock.
5. **PC default output changes (headset unplugged/replugged)** — the stream follows the new default sink without crashing. → Task 8 manual check step; PW stream created without a fixed target node.

---

## File Structure

```
Cargo.toml                         workspace: core, core-ffi, desktop, spike/spike-rx
spike/spike-rx/src/main.rs         Phase 0 throwaway receiver + latency meter
spike/android/                     Phase 0 throwaway Android capture app
core/src/lib.rs                    re-exports
core/src/proto.rs                  AudioPacket, ControlMsg, PROTOCOL_VERSION, framing
core/src/audio/config.rs           AudioConfig, LatencyMode
core/src/audio/codec.rs            OpusEncoder, OpusDecoder wrappers
core/src/audio/jitter.rs           adaptive JitterBuffer
core/src/audio/silence.rs          SilenceGate
core/src/identity.rs               DeviceIdentity (Ed25519 cert), Fingerprint
core/src/trust.rs                  TrustStore (paired devices, JSON file)
core/src/transport/tls.rs          pinned rustls verifiers + quinn configs
core/src/session/sender.rs         SenderSession (phone side)
core/src/session/receiver.rs       ReceiverServer + PhoneStream events (PC side)
core/tests/loopback.rs             end-to-end sender→receiver integration tests
core/examples/fake_phone.rs        test sender: streams a 440 Hz tone (used by desktop manual checks)
core-ffi/src/lib.rs                UniFFI exports (HbSender, events)
core-ffi/src/jni_hot.rs            raw JNI pushPcm(ByteBuffer) hot path
desktop/src/main.rs                eframe entry
desktop/src/app.rs                 minimal Phase-1 egui UI
desktop/src/receiver.rs            runs ReceiverServer, per-phone decode pipelines
desktop/src/player.rs              PwPlayer (PipeWire stream) + DriftCorrector
desktop/src/settings.rs            settings + data dir
android/                           Gradle project, module :app
android/app/src/main/java/app/headsetbridge/MainActivity.kt
android/app/src/main/java/app/headsetbridge/ui/HomeScreen.kt
android/app/src/main/java/app/headsetbridge/capture/CaptureService.kt
android/app/src/main/java/app/headsetbridge/core/CoreBridge.kt
tools/build-android-core.sh        cargo-ndk build → android/app/src/main/jniLibs + uniffi Kotlin bindings
```

---

### Task 0: Toolchain

**Files:** none (machine setup) — record results in `docs/dev-setup.md`.

Already present: Rust 1.100, Android SDK at `~/Android/Sdk` (platforms 35, build-tools 35, cmdline-tools, adb). Missing: JDK, NDK, PipeWire/clang dev headers, Android Rust targets.

- [ ] **Step 1: Ask the owner to run the sudo installs** (Claude can't run sudo):
  `sudo apt install openjdk-21-jdk libpipewire-0.3-dev libclang-dev clang`
- [ ] **Step 2:** `~/Android/Sdk/cmdline-tools/latest/bin/sdkmanager "ndk;28.2.13676358" "platforms;android-36" "build-tools;36.0.0"` (use the newest NDK sdkmanager lists if that one is gone).
- [ ] **Step 3:** `rustup target add aarch64-linux-android x86_64-linux-android && cargo install cargo-ndk`
- [ ] **Step 4: Phone setup (owner):** enable Developer options + USB debugging on the POCO, connect USB, accept the RSA prompt. Verify: `adb devices` lists the phone as `device`.
- [ ] **Step 5:** Verify: `java -version` shows 21; `pkg-config --modversion libpipewire-0.3` prints 1.6.x; `ls ~/Android/Sdk/ndk` non-empty. Write these into `docs/dev-setup.md`, commit.

### Task 1: Phase 0 spike — capture + raw UDP + latency measurement (throwaway, no tests)

**Files:** `spike/spike-rx/`, `spike/android/` (minimal single-module app).

- [ ] **Step 1: spike-rx** — binds UDP 47000; packets are `[u32 seq][u64 phone_ts_us][PCM16 stereo 480 frames]`; plays via `pipewire` with a 20 ms ring buffer; prints received rate, loss, inter-arrival jitter p50/p99 every second.
- [ ] **Step 2: latency marker** — spike-rx also listens for marker packets `[0xFFFFFFFF][u64 phone_ts_us]`. On marker arrival at PC time T0 it scans the next 500 ms of received-and-played audio for a click onset (first sample with |x| > 0.5 full-scale) at PC output time T1 (time the sample leaves the ring buffer + PipeWire-reported output latency). Prints `latency_ms = T1 - T0` (marker one-way network time ≈ 1 ms on LAN, ignored).
- [ ] **Step 3: spike Android app** — one Activity with "Start" (requests MediaProjection, starts FGS type `mediaProjection`), host IP field, and "Click" button. Service: `AudioRecord` with `AudioPlaybackCaptureConfiguration` (usages MEDIA, GAME, UNKNOWN), 48 kHz stereo PCM16, reads 480-frame blocks, sends UDP. "Click" plays a 5 ms full-scale click through `AudioTrack` (`USAGE_MEDIA`, low-latency performance mode) and sends a marker at the moment of `write()`.
- [ ] **Step 4: Run on the POCO over Wi-Fi and over USB tethering.** Record 20 click measurements per link, p50/p95, plus subjective reels lip-sync. Also note HyperOS behavior (does the service survive screen-off 10 min?).
- [ ] **Step 5: Go/no-go** — write results to `docs/spike-results.md` and apply the Global Constraints thresholds. **Stop and report to the owner** before Task 2 if > 150 ms. Commit.

### Task 2: Workspace + protocol

**Files:** Create `Cargo.toml`, `core/Cargo.toml`, `core/src/lib.rs`, `core/src/proto.rs`.

**Interfaces — Produces:**
- `pub const PROTOCOL_VERSION: u16 = 1;`
- `pub struct AudioPacket { pub seq: u32, pub capture_ts_us: u64, pub payload: Bytes }` with `fn encode(&self) -> Bytes` / `fn decode(b: &[u8]) -> Result<AudioPacket, ProtoError>`. Layout: `[u8 kind=1][u32 seq BE][u64 ts BE][payload]`.
- `#[derive(Serialize, Deserialize)] pub enum ControlMsg { Hello { protocol: u16, device_name: String, device_kind: DeviceKind }, StreamStart { config: AudioConfig }, StreamStop, Ping { t_us: u64 }, Pong { t_us: u64 }, LatencyMarker { capture_ts_us: u64 } }`, `DeviceKind { Phone, Pc }`.
- `async fn write_ctrl(w: &mut quinn::SendStream, m: &ControlMsg) -> Result<()>` / `async fn read_ctrl(r: &mut quinn::RecvStream) -> Result<ControlMsg>` — u32 BE length prefix + postcard; reject frames > 64 KiB.

- [ ] **Step 1: Tests** in `proto.rs`: `audio_packet_roundtrip` (seq=u32::MAX, ts=123, 200-byte payload); `audio_packet_rejects_short` (decode of 12 bytes → `Err`); `audio_packet_rejects_wrong_kind`; `ctrl_roundtrip_all_variants` (over `tokio::io::duplex`-backed quinn-free helper `write_frame/read_frame` on generic `AsyncWrite/AsyncRead`); `ctrl_rejects_oversize` (length 70 000 → `Err`).
- [ ] **Step 2:** `cargo test -p hb-core proto` → FAIL (not defined).
- [ ] **Step 3:** Implement. Make `write_ctrl/read_ctrl` thin wrappers over generic `write_frame/read_frame<T: AsyncWrite/AsyncRead + Unpin>`.
- [ ] **Step 4:** `cargo test -p hb-core proto` → PASS.
- [ ] **Step 5:** Commit `feat(core): wire protocol`.

### Task 3: Audio config, Opus codec, silence gate

**Files:** `core/src/audio/{mod,config,codec,silence}.rs`.

**Interfaces — Produces:**
- `#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)] pub enum LatencyMode { Low, Balanced, Stable }`
- `pub struct AudioConfig { pub sample_rate: u32, pub channels: u8, pub frame_ms: u8, pub bitrate_bps: u32, pub fec: bool }`; `AudioConfig::for_mode(m: LatencyMode) -> AudioConfig`: Low = 48000/2/5 ms/160 000/fec false; Balanced = 48000/2/10/160 000/false; Stable = 48000/2/10/128 000/true. `fn samples_per_frame(&self) -> usize` (per channel).
- `pub struct OpusEncoder` — `new(cfg: &AudioConfig) -> Result<Self>`, `encode(&mut self, pcm: &[i16]) -> Result<Vec<u8>>` (interleaved, exactly `samples_per_frame*channels`, else `Err`).
- `pub struct OpusDecoder` — `new(cfg) -> Result<Self>`, `decode(&mut self, packet: Option<&[u8]>) -> Result<Vec<i16>>`; `None` = packet loss concealment, returns one frame.
- `pub struct SilenceGate` — `new(sample_rate: u32, hold_ms: u32 /*1000*/)`, `fn should_send(&mut self, pcm: &[i16]) -> bool`: true while any sample ≠ 0 or within hold_ms of the last non-zero sample.

- [ ] **Step 1: Tests:** `codec_roundtrip_sine_snr` (1 kHz sine, 100 frames Balanced; after skipping first 5 frames, SNR of decoded vs input (aligned by the codec's lookahead, found by cross-correlation) ≥ 20 dB); `codec_rejects_wrong_frame_len`; `decoder_plc_returns_full_frame` (`decode(None)` length = 960); `for_mode_values` (assert the exact values above); `silence_gate_holds_then_stops` (one non-zero frame then 99 zero frames at 10 ms: frames 0..=100 ms after the last sound … true through 1000 ms, false after); `silence_gate_resumes_immediately`.
- [ ] **Step 2:** run `cargo test -p hb-core audio` → FAIL.
- [ ] **Step 3:** Implement with `rusty-opus` (application Audio for Balanced/Stable, RestrictedLowDelay for Low; set bitrate; in-band FEC + packet-loss-percent 10 when `fec`).
- [ ] **Step 4:** tests PASS. **Step 5:** commit `feat(core): opus codec, latency modes, silence gate`.

### Task 4: Adaptive jitter buffer

**Files:** `core/src/audio/jitter.rs`.

**Interfaces — Produces:**
- `pub struct JitterBuffer` — `new(frame_ms: u8, min_target_ms: u32, max_target_ms: u32)`; `fn push(&mut self, pkt: AudioPacket, arrival_us: u64)`; `fn pop(&mut self, now_us: u64) -> Pop`; `fn target_ms(&self) -> u32`; `fn depth_ms(&self) -> u32`.
- `pub enum Pop { Frame(Bytes), Missing /* run PLC */, Underrun /* output silence */ }`.
- Mode defaults (used by desktop): Low 10–30 ms, Balanced 20–60 ms, Stable 60–200 ms.

Algorithm (not determined by the tests, so pinned here): keep a seq-indexed map. Before playout starts, buffer until depth ≥ target. Each `pop` returns the next expected seq (Frame if present, Missing if absent but later packets exist, Underrun if empty → re-buffer to target). Drop packets older than the next expected seq. Track inter-arrival jitter as an EWMA (α = 1/16) of |Δarrival − Δcapture|. Target = clamp(3 × jitter + frame_ms, min, max). If depth > target + 2 frames for 500 ms, skip one frame (drop oldest) to shrink latency.

- [ ] **Step 1: Tests:** `in_order_playout`; `reorder_within_window` (push 1,3,2 → pops 1,2,3); `loss_yields_missing` (push 1,3 → Frame, Missing, Frame); `late_packet_dropped`; `underrun_rebuffers`; `target_grows_with_jitter` (random ±15 ms arrival jitter → target ≥ 40 ms in Balanced); `target_shrinks_when_stable`; **`drift_keeps_latency_bounded`** (sender clock 0.1 % fast, simulate 1 h of 10 ms frames: depth_ms never exceeds max_target_ms + 20 and the buffer never underruns more than once after warm-up).
- [ ] **Step 2–4:** fail → implement → pass (`cargo test -p hb-core jitter`).
- [ ] **Step 5:** commit `feat(core): adaptive jitter buffer`.

### Task 5: Identity, trust store, pinned TLS

**Files:** `core/src/identity.rs`, `core/src/trust.rs`, `core/src/transport/{mod,tls}.rs`.

**Interfaces — Produces:**
- `pub struct Fingerprint(pub [u8; 32])` (SHA-256 of cert DER); `fn short_code(&self) -> String` — 6 decimal digits from the first 4 bytes, used for on-screen confirmation.
- `pub struct DeviceIdentity { cert_der, key_der }` — `generate(name: &str) -> Result<Self>` (rcgen Ed25519, SAN `hb.local`), `load_or_create(dir: &Path, name: &str) -> Result<Self>` (files `identity.der`, `identity.key`, key file mode 0600), `fingerprint() -> Fingerprint`.
- `pub struct TrustStore` — `load(path) -> Result<Self>`, `add(fp, name: String)`, `remove(&fp)`, `contains(&fp) -> bool`, `list() -> Vec<TrustedDevice>`, `save()`. JSON `{ "devices": [{ "fingerprint": hex, "name", "added_at" }] }`.
- `pub fn server_config(id: &DeviceIdentity, policy: ClientPolicy) -> quinn::ServerConfig` where `ClientPolicy = Arc<dyn Fn(&Fingerprint) -> bool + Send + Sync>` (lets the desktop accept an unknown client into a "pending approval" state — see Task 6).
- `pub fn client_config(id: &DeviceIdentity, server_fp: Option<Fingerprint>) -> quinn::ClientConfig` — `None` = trust-on-first-use (accept any, report the fingerprint); `Some` = pinned.
- Both: ALPN `hb/1`, datagrams enabled, keep-alive 2 s, idle timeout 8 s.

- [ ] **Step 1: Tests:** `identity_persists` (load_or_create twice → same fingerprint); `short_code_is_6_digits`; `trust_store_roundtrip`; `pinned_client_rejects_other_server`; **`unknown_client_rejected`** (policy returns false → handshake error on client, server endpoint still accepts a second, trusted client).
- [ ] **Step 2–4:** fail → implement (rustls custom `ServerCertVerifier`/`ClientCertVerifier` comparing SHA-256 of end-entity cert; client certs required) → pass.
- [ ] **Step 5:** commit `feat(core): device identity, trust store, pinned TLS`.

### Task 6: Sessions (sender + receiver) and loopback integration

**Files:** `core/src/session/{mod,sender,receiver}.rs`, `core/tests/loopback.rs`.

**Interfaces — Consumes:** Tasks 2–5. **Produces:**
- `pub struct SenderSession` — `async fn connect(addr: SocketAddr, id: &DeviceIdentity, server_fp: Option<Fingerprint>, device_name: &str) -> Result<(SenderSession, Fingerprint /*server*/)>`; `async fn start(&mut self, cfg: AudioConfig) -> Result<()>`; `fn push_pcm(&mut self, pcm: &[i16]) -> Result<()>` (silence gate → encode → datagram; never blocks: drops the frame if the datagram send buffer is full); `async fn send_marker(&mut self, capture_ts_us: u64)`; `async fn stop(&mut self)`; `fn stats(&self) -> SenderStats { rtt_ms: f32, frames_sent: u64, frames_gated: u64, bytes_sent: u64 }`.
- Auto-reconnect: `pub struct SenderSupervisor` — `new(addr, id, server_fp, name, cfg) -> Self`; `fn push_pcm(&self, pcm: &[i16])` (forwards to the current session or discards while disconnected); background task reconnects with backoff 0.5 s → 5 s; `fn state(&self) -> ConnState { Connecting, Connected { rtt_ms }, Disconnected }`; `fn subscribe(&self) -> watch::Receiver<ConnState>`.
- `pub struct ReceiverServer` — `async fn bind(port: u16 /*default 47820*/, id: DeviceIdentity, trust: Arc<RwLock<TrustStore>>) -> Result<Self>`; `fn events(&self) -> mpsc::Receiver<ReceiverEvent>`; `fn approve(&self, fp: Fingerprint, name: String)`; `fn reject(&self, fp: Fingerprint)`; `fn local_port(&self) -> u16`.
- `pub enum ReceiverEvent { PairingRequest { fp: Fingerprint, name: String, code: String }, PhoneConnected { fp, name, config: AudioConfig, audio: mpsc::Receiver<(AudioPacket, u64 /*arrival_us*/)> }, PhoneDisconnected { fp }, Marker { fp, capture_ts_us: u64, arrival_us: u64 } }`.
- Pairing flow (TOFU, Phase 1): unknown phone completes TLS under a permissive policy but is held in `PairingRequest` until `approve` (added to trust store, `Hello` accepted) or `reject`/30 s timeout (connection closed with code 1). The phone shows the same `short_code` for the user to compare.

- [ ] **Step 1: Integration tests** (`core/tests/loopback.rs`, 127.0.0.1, temp dirs): `stream_1000_frames_loopback` (≥ 999 received, seq strictly increasing after jitter buffer); `pairing_approve_then_stream`; `pairing_reject_closes`; **`server_survives_rejected_client`** (rejected phone, then trusted phone streams fine); **`sender_reconnects_after_receiver_restart`** (drop server, rebind same port & identity after 1 s → supervisor returns to `Connected` within 6 s and frames flow); `silence_not_sent` (100 zero frames → frames_sent stays 0 after the hold window); `marker_delivered`.
- [ ] **Step 2–4:** fail → implement → `cargo test -p hb-core --test loopback` PASS.
- [ ] **Step 5:** commit `feat(core): sender/receiver sessions with pairing and reconnect`.

### Task 7: FFI for Android

**Files:** `core-ffi/Cargo.toml` (crate-type `cdylib`, `staticlib`), `core-ffi/src/lib.rs`, `core-ffi/src/jni_hot.rs`, `core-ffi/uniffi.toml`, `tools/build-android-core.sh`.

**Interfaces — Produces (Kotlin sees, package `uniffi.hb_core_ffi`):**
- `object HbSender(dataDir: String, deviceName: String)` with `connect(host: String, port: UShort, pinnedFingerprintHex: String?)` (non-blocking; starts supervisor), `startStream(mode: LatencyMode)`, `stopStream()`, `sendLatencyMarker()`, `disconnect()`, `state(): ConnState`, `stats(): SenderStats`, `serverFingerprintHex(): String?`, `shortCode(): String?`, `handle(): ULong` (opaque pointer for the hot path), `setListener(l: HbListener)`.
- `callback interface HbListener { fun onStateChanged(state: ConnState) }`.
- Hot path: `external fun pushPcm(handle: Long, buf: java.nio.ByteBuffer, frames: Int)` exported as `Java_app_headsetbridge_core_NativeAudio_pushPcm` — reads a direct ByteBuffer of interleaved PCM16 LE without copying into a JVM array; no allocation per call (reuse a scratch `Vec<i16>` inside HbSender).
- Internal multi-thread tokio runtime (2 workers) owned by `HbSender`.
- `tools/build-android-core.sh`: `cargo ndk -t arm64-v8a -t x86_64 -o android/app/src/main/jniLibs build -p hb-core-ffi --release` then `cargo run -p hb-core-ffi --bin uniffi-bindgen generate --library <so> --language kotlin --out-dir android/app/src/main/java`.

- [ ] **Step 1: Test** `core-ffi/tests/smoke.rs`: `hbsender_lifecycle_against_loopback_receiver` (Rust-side: create HbSender, connect to a ReceiverServer that auto-approves, push 100 frames through the same internal fn the JNI path calls, assert receiver got ≥ 99).
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5:** run `tools/build-android-core.sh`; expected: `android/app/src/main/jniLibs/arm64-v8a/libhb_core_ffi.so` exists and the Kotlin binding file is generated. Commit `feat(ffi): android bindings`.

### Task 8: Desktop receiver + PipeWire player

**Files:** `desktop/Cargo.toml`, `desktop/src/{main,receiver,player,settings}.rs`.

**Interfaces — Consumes:** `ReceiverServer`, `JitterBuffer`, `OpusDecoder`. **Produces:**
- `pub struct PwPlayer` — `new(stream_name: &str, cfg: &AudioConfig) -> Result<Self>` (own PipeWire main-loop thread; stream with `media.role=Music`, `node.name=headsetbridge.<fp-short>`, `media.name=Phone audio — <name>`, no fixed `target.object` so it follows the default sink); `fn producer(&self) -> rtrb::Producer<i16>`; `fn set_volume(&self, v: f32)`; `fn output_delay_us(&self) -> u64` (from `pw_stream_get_time`).
- `pub struct DriftCorrector` — `new(sample_rate: u32, channels: u8)`; `fn process(&mut self, input: &[i16], ring_fill_ms: f32, target_ms: f32) -> Vec<i16>`: rubato `FastFixedIn` ratio nudged ±0.2 % max with a P-controller on (ring_fill − target).
- `pub struct PhonePipeline` (one per connected phone, tokio task): every frame_ms tick → `jitter.pop` → decode (PLC on Missing, zeros on Underrun) → drift corrector → ring buffer. On `Marker` events, compute latency like the spike and log `latency_ms`.
- `pub struct Settings { port: u16 /*47820*/, volume_per_phone: HashMap<String, f32>, latency_mode: LatencyMode }` stored at `directories::ProjectDirs("app","headsetbridge","HeadsetBridge").config_dir()/settings.json`.

- [ ] **Step 1: Tests:** `drift_corrector_converges` (input steady, ring fill 10 ms over target → after 5 s of simulated frames output/input ratio < 1 and fill error shrinks below 2 ms); `drift_corrector_ratio_capped` (|ratio − 1| ≤ 0.002 always); `settings_defaults_and_roundtrip`.
- [ ] **Step 2–4:** fail → implement → `cargo test -p hb-desktop` PASS.
- [ ] **Step 5: Manual check (Review Focus 5):** run `cargo run -p hb-desktop -- --headless --auto-approve` with the spike Android app replaced by a `core/examples/fake_phone.rs` sending a 440 Hz tone; hear it in the Rapoo headset; see "Phone audio — fake" in GNOME Settings → Sound; unplug and replug the headset → audio moves to the active device and returns, no crash.
- [ ] **Step 6:** commit `feat(desktop): receiver and pipewire player`.

### Task 9: Desktop minimal UI (Phase-1 functional, not final polish)

**Files:** `desktop/src/app.rs`, `desktop/src/main.rs`.

- [ ] **Step 1:** eframe app (wgpu renderer, Wayland + X11) with: status header (listening port + this PC's LAN IPs), pairing prompt modal (phone name + 6-digit code, Approve / Reject), connected phones list (name, latency ms from last marker or RTT, volume slider bound to `PwPlayer::set_volume` and persisted), latency-mode selector. UI runs at 0 fps when idle (request repaint only on events / 10 Hz while streaming).
- [ ] **Step 2: Manual check:** pair the fake phone via the modal; volume slider audibly changes level; restarting the app keeps the phone trusted (no prompt).
- [ ] **Step 3:** commit `feat(desktop): phase-1 UI`.

### Task 10: Android app — capture service + minimal UI

**Files:** `android/settings.gradle.kts`, `android/build.gradle.kts`, `android/app/build.gradle.kts`, `android/app/src/main/AndroidManifest.xml`, Kotlin files listed in File Structure.

**Interfaces — Consumes:** Task 7 bindings.
- `CaptureService : Service` — FGS `foregroundServiceType="mediaProjection"`; started with the MediaProjection result `Intent`; builds `AudioRecord` (48 kHz, stereo, PCM16, buffer = 4 × 10 ms) with `AudioPlaybackCaptureConfiguration` adding usages `USAGE_MEDIA`, `USAGE_GAME`, `USAGE_UNKNOWN`; dedicated thread with `THREAD_PRIORITY_URGENT_AUDIO` reading 480-frame blocks into one reused direct `ByteBuffer` and calling `NativeAudio.pushPcm`. Holds a `PARTIAL_WAKE_LOCK` and `WifiManager.WIFI_MODE_FULL_LOW_LATENCY` lock while streaming. The projection and AudioRecord live for the whole session; network loss only changes `HbSender` state (the supervisor reconnects) — never stops capture. Registers `MediaProjection.Callback.onStop` to end cleanly. Notification shows state + "Stop" action.
- `CoreBridge` — singleton owning `HbSender(filesDir, Build.MODEL)`, exposes `StateFlow<ConnState>`, persists PC host/port/pinned fingerprint in DataStore.
- `HomeScreen` (Compose M3): host + port fields, Connect → shows "Confirm code 123456 on your PC", Start streaming (launches the MediaProjection consent), Stop, live state + RTT, "Latency test" button (plays click via `AudioTrack` USAGE_MEDIA and calls `sendLatencyMarker()`).
- Manifest permissions: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PROJECTION`, `RECORD_AUDIO`, `POST_NOTIFICATIONS`, `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `WAKE_LOCK`.

- [ ] **Step 1: Unit test** `CoreBridgeTest` (Robolectric): persisted host/port/fingerprint survive a re-create.
- [ ] **Step 2–4:** fail → implement → `./gradlew :app:testDebugUnitTest` PASS; `./gradlew :app:assembleDebug` builds.
- [ ] **Step 5:** `adb install -r app/build/outputs/apk/debug/app-debug.apk`; pair with the desktop app; play an Instagram reel → heard in the headset.
- [ ] **Step 6: Manual checks (Review Focus 2 & 4):** turn PC Wi-Fi off 10 s and back → audio resumes by itself without a new consent prompt; screen off for 10 min while music plays → no gaps; run "Latency test" 20× on Wi-Fi and on USB tethering, record p50/p95 vs the ≤ 60 / ≤ 40 ms targets in `docs/spike-results.md`; check battery drain over 1 h of streaming (< ~4 %).
- [ ] **Step 7:** commit `feat(android): capture service and phase-1 UI`.

---

## Later plans (written after this one lands)

Phase 2 smart connectivity (mDNS, QR pairing, USB/hotspot preference, path switching + netem harness) → Phase 3 notifications & call alerts → Phase 4 full UI polish & rules (mock-ups reviewed with the owner first) → Phase 5 multi-device → Phase 6 online service (accounts, rendezvous, relay) → Phase 7 release.
