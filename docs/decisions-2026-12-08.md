# Decisions made on the owner's behalf (2026-12-08)

Every call Claude made without asking, with what it costs if wrong. Source: the build ledgers.

## Phase 0–1 (LAN MVP) and review fixes

- - T2→T6: ControlMsg::StreamStart{config: AudioConfig} needs AudioConfig (T3) serde — Ruling: define AudioConfig/LatencyMode in T2's crate early (audio/config.rs created in T2 as a stub with serde derive, values filled/tested in T3) — ordering only — none.
- Task 0: Ruling: NDK 30.0.16248370 instead of 28.x (plan allowed newest) — none.
- Task 1: Ruling: run Tasks 2-6 (pure Rust core, no capture-path dependency) while the phone measurement is pending; go/no-go still gates Tasks 7-10 — owner's phone not yet connected — if >150 ms, core transport/codec work still reusable, only capture path changes.
- Task 2: Ruling: no quinn-specific write_ctrl/read_ctrl wrappers — quinn streams implement tokio AsyncRead/AsyncWrite so generic write_frame/read_frame are used directly — none. AudioConfig/LatencyMode defined here (pre-flight ruling).
- Task 3: Ruling: added tests silence_gate_starts_closed and decoder_rejects_garbage_without_panic beyond the brief — gate starts closed so an idle phone sends nothing; garbage packets must not panic the PC — none.
- Task 4: Ruling: jitter measured as RFC3550 transit-difference EWMA with the reference reset after an underrun (so a silence-gate gap doesn't spike the target) — plan said |Δarrival−Δcapture|, which is the same quantity — none.
- Task 4: Ruling: added symmetric "stretch" (depth < target for 500 ms → one PLC frame without advancing) + test slow_sender_does_not_underrun_repeatedly — plan only handled fast-sender drift; slow drift would otherwise cause a silence gap every ~20 s at 0.1% — if wrong, one extra PLC frame per drift period.
- Task 4: Ruling: target_grows_with_jitter uses ±20 ms (plan said ±15 ms) — with 3×EWMA, ±15 ms sits right at the 40 ms threshold and would make the test flaky — none.
- Task 5: Ruling: rustls ring provider (deprecated for lacking post-quantum KX) instead of aws-lc-rs — ring cross-compiles to Android with just the NDK; aws-lc-rs needs CMake — cost: no PQ key exchange until we switch providers (one-line change later).
- Task 5: Ruling: added peer_fingerprint(conn) helper + tests distinct_identities_differ, fingerprint_hex_roundtrip, add_same_device_twice_keeps_one_entry, pinned_client_accepts_matching_server — needed by Task 6/7 (TOFU reads the server fp back from the connection) — none.
- Task 6: Ruling: pairing code = short_code(SHA-256(server_fp ‖ client_fp)) via identity::pairing_code, not the phone's own short_code — a MITM with different certs on each leg yields mismatched codes — none.
- Task 6: Ruling: added ControlMsg::Welcome (PC→phone accept); reject = QUIC close code 1 — plan had no accept message — none.
- Task 6: Ruling: SenderSession split into open() → PendingSession{pairing_code, server_fingerprint} → accepted(); connect() kept as convenience — the phone must show the code while waiting — none.
- Task 6: Ruling: SenderSession start/stop/send_marker are sync (control writes go through a channel to a writer task) instead of async — lets SenderSupervisor hold sessions in a std Mutex and keeps push_pcm lock-free of awaits — none.
- Task 6: Ruling: SenderSupervisor API = spawn(addr,id,server_fp,name) + start_stream(cfg)/stop_stream()/send_marker()/stats()/server_fingerprint()/shutdown(); ConnState gains AwaitingApproval{code} and Rejected (supervisor stops retrying after rejection) — pairing happens before streaming on Android — none.
- Task 6: Ruling: ReceiverServer::bind takes the PC's display name (sent in Welcome); events via take_events() (once) — none.
- Task 6: Ruling: 3 s connect timeout per attempt so a reconnect isn't stuck behind QUIC's 8 s idle timeout — none.
- Task 6: Ruling: receiver caps concurrent pending pairings at 4 and drops audio when its 512-packet queue is full (never blocks the connection) — DoS guard — none.
- Task 6: Ruling: receiver binds IPv4 0.0.0.0 only in Phase 1 — IPv6 belongs with Phase 2 discovery — phones on IPv6-only networks can't connect yet.
- Task 8: Ruling: playout is pulled by the PipeWire ring (refill to 15 ms every 2 ms tick) and DriftCorrector is driven by the jitter buffer's smoothed depth vs its target (not the ring fill) — one correction loop handles phone-vs-soundcard drift; the ring is clocked by the sound card — if wrong, drift shows up as JB skip/stretch PLC frames.
- Task 8: Ruling: DriftCorrector uses rubato 5.1 Async::new_poly (Septic), Kp 0.001/ms, ±0.2% cap — rubato 5 replaced FastFixedIn — none.
- Task 8: Ruling: PwPlayer::new(stream_name, node_name, cfg) + write()/fill_ms() instead of exposing an rtrb producer; output_delay_us = one 256-frame quantum estimate (no pw_stream_get_time) — simpler, ~5 ms accuracy on the latency readout.
- Task 8: Ruling: Hub (receiver.rs) owns server + pipelines with HubState/HubCmd for the UI; pipelines are std threads (no async in the audio path) — none.
- Task 8: Ruling: fixed latency click: 1 kHz square burst (was 24 kHz Nyquist square, filtered by Opus) in fake_phone and spike app; click detected on decoded PCM before resampling — found by manual run (2/5 clicks measured → 5/5).
- Task 9: Ruling: eframe glow renderer instead of wgpu — lighter binary/RAM and faster start (ytm-rs also defaults to glow, wgpu opt-in) — switch is a feature flag.
- Task 9: Ruling: latency-mode changes go through HubCmd::SetLatencyMode so the Hub is the only settings writer (App no longer saves on drop, which would clobber volumes) — none.
- Task 9: Ruling: Task 7 (FFI) proceeds before the spike result — it wraps the core and is independent of the capture path; Task 10 remains gated on go/no-go — none.
- Task 7: Ruling: raw jni-sys (v1_4 table) for the pushPcm hot path instead of the jni crate — jni 0.22 reworked its API; one call needed — none.
- Task 7: Ruling: ConnState gains Idle (no connect yet); HbListener is a uniffi with_foreign trait; connect() resolves host via ToSocketAddrs; HbSender::push_pcm_le is the shared Rust entry for JNI and tests — none.
- Task 7: Ruling: release profile lto=thin, codegen-units=1, strip=true; jniLibs + generated uniffi Kotlin are gitignored build outputs of tools/build-android-core.sh — none.
- Task 1: Ruling: spike-rx needed pw-play --raw (stdin raw PCM) — found on first run — none.
- Task 1: Ruling: GO with target relaxed to 100 ms (estimated ~75–80 ms; capture+net median ~36 ms, 0 loss) — per design thresholds.
- Task 1: Ruling: USB-tethering measurement deferred to Phase 2 — needs the owner to reconfigure PC networking; Wi-Fi already decides go/no-go — if USB is worse we learn it in Phase 2.
- Task 10: Ruling: paired-PC persistence uses SharedPreferences, not DataStore — one small record, synchronous reads at app start; no extra dependency — cost if wrong: swap the store class later, nothing else depends on it.
- Task 10: Ruling: compileSdk 37.2 (targetSdk 36) — Compose BOM 2026.12.00 requires compileSdk 37 — cost if wrong: none at runtime; target behaviour stays API 36.
- Task 10: Ruling: Robolectric tests run with a plain Application (@Config) — HbApp loads the native Rust library, which the JVM test host can't — cost if wrong: HbApp init isn't covered by unit tests; covered by on-device run.
- Task 10: Ruling: latency click uses one pre-warmed AudioTrack (LatencyClick) — the spike's 200–370 ms outliers came from creating a track per tap — cost if wrong: none.
- Final: Ruling: 6-digit pairing code can be ground by an active MITM during first pairing — not fixed in Phase 1; Phase 2 replaces it with QR pairing carrying a one-time secret, and docs no longer call the code MITM-proof — cost if wrong: an attacker who is actively intercepting the LAN at the exact moment of first pairing could pair instead of the PC.
- Final: fixed capture spin/crash on AudioRecord errors and denied permission — no automated test (service needs a device); verified by lint + on-device install. Ruling: covered by on-device checks, not unit tests — cost if wrong: a regression in error paths goes unnoticed until a user hits it.
- Final: Ruling: NewApi ignored for generated uniffi/** — UniFFI checks Class.forName("java.lang.ref.Cleaner") and falls back to JNA — cost if wrong: none; our own code stays linted.

## Handy release

- Ruling: tests for media policy, discovery and autostart were written in the same step as the code, not watched failing first — owner away and asked for speed — cost if wrong: a test could pass for the wrong reason.
- Ruling: privacy mode parks STREAM_MUSIC at 0 rather than muting capture — verified on the owner's phone that capture is taken before device volume (volume 1/15 → full-level PC signal) — cost if wrong: on a device that applies volume before capture, privacy mode would silence the PC too; needs an on-device check at volume 0.
- Ruling: auto-pause covers MPRIS players only (browsers, Spotify, VLC, most Linux players) — the standard Linux media-control interface — cost if wrong: games and apps without MPRIS neither pause nor count as "PC playing".
- Ruling: phone UI is always the brand dark theme, no dynamic color — matches the PC app — cost if wrong: no light theme yet.
- Ruling: "close to tray" minimizes instead of hiding — Wayland can't hide windows — cost if wrong: the window stays in the dock while minimized.
- Ruling: Forget on the PC does not cut a live connection; it takes effect on the next connect — cost if wrong: a forgotten phone keeps streaming until it reconnects.
- Ruling: a never-approved phone retries pairing (new prompt) every ≤5 s — pairing timeouts are now retryable — cost if wrong: repeated prompts until the user approves, rejects, or the phone stops.

## Deferred minor findings from the code review

- JNI handle is a raw pointer with no ownership; wrap in catch_unwind
- validate StreamStart AudioConfig on the PC (hostile sample_rate aborts)
- possible L/R swap in PW RT callback (pop per sample)
- start_stream race before session publish
- stale Disconnected from old supervisor can overwrite state on phone
- pinned PC identity change retries forever without a clear message
- --auto-approve should be dev-only
- DNS resolution on main thread in connect()
- drift test bound looser than target
- Wi-Fi low-latency lock inactive with screen off
- onDestroy joins capture thread on main thread; settings.json written on every volume drag
