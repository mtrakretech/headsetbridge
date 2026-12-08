# Phone → PC Headset Audio Bridge — Design

*Working name: **HeadsetBridge** (placeholder, rename before launch). Date: 2026-12-08.*

## 1. Intent and why

The owner wears a USB headset (Rapoo Gaming Headset) plugged into a Linux PC. When the Android phone
(POCO X4 GT, Android 14) plays something — Instagram reels, videos, music, games, notification
sounds — or rings, the owner doesn't hear it because the headset is on. The product makes **everything
the phone plays come out of the PC headset**, automatically, with no fiddling, over whatever link
exists between the two devices (same Wi‑Fi router, phone hotspot, USB cable, Bluetooth tethering, or
across the internet).

It is a **public, completely free product from day one** (no paid tier, no ads, no payments): accounts,
store releases, and a relay so it works even when the devices are on different networks. All features
ship in the first public release. It must feel premium: fast, reliable,
battery‑friendly, with the most elegant UI on both sides.

## 2. Goals (v1)

1. **Media audio streaming** phone → PC: any app audio Android lets us capture (media, games, video,
   unknown usages), with **~30–60 ms end‑to‑end latency on LAN/USB** so reels stay in lip‑sync.
2. **Notification mirroring**: each phone notification appears as a desktop notification on the PC and
   plays a sound in the headset (per‑app configurable, mutable).
3. **Incoming‑call alert**: when the phone rings, the PC shows caller name/number and plays a ring in
   the headset so the owner knows to take the headset off / pick up the phone. Optional "decline" and
   "silence ringer" actions from the PC.
4. **Many‑to‑many**: several phones can stream to one PC at the same time (each is its own PipeWire
   stream, mixed by the PC), and one phone can stream to several PCs at once (encode once, send to
   each). Per‑device volume/mute and per‑device rules.
5. **Smart switching**: discover the phone automatically, pick the best link (USB > direct Wi‑Fi/hotspot
   > relay), and **move between links without dropping the session**.
6. **Smart rules & customization**: per‑app allow/deny list, auto‑start when phone and PC are near
   (same network/USB), auto‑duck PC audio while phone audio plays, volume control from both sides,
   latency mode (Low / Balanced / Stable), output device choice on PC, notification sound mapping.
7. **Online service (free)**: user accounts, device registry, pairing across networks, rendezvous and
   relay infrastructure. No licensing, billing or plan enforcement.
8. **Elegant UI**:
   - Android: Jetpack Compose + Material 3 Expressive, in the spirit of
     [Orion Store](https://github.com/RookieEnough/Orion-Store) (Compose BOM, M3 Expressive, Coil,
     OkHttp, kotlinx‑serialization, shared‑element/animated transitions).
   - Linux: egui/eframe (wgpu renderer, tray icon, native Wayland), in the spirit of
     [ytm-rs](https://github.com/grapedjuice/ytm-rs).

## 3. Non‑goals (v1)

- **Phone call audio** (cellular, WhatsApp, Telegram calls). Android 14 forbids capturing
  `USAGE_VOICE_COMMUNICATION` without root. Future path: PC acts as a Bluetooth HFP headset
  (needs a Bluetooth adapter on the PC); kept out of v1 by the owner's choice.
- PC → phone audio, microphone forwarding, video, screen mirroring.
- iOS.
- Desktop OSes other than Linux in v1 (egui/QUIC/Opus are cross‑platform, so Windows/macOS stay possible
  later; only the PipeWire output and tray code are Linux‑specific).
- Any paid features, payments, licensing, ads.

## 4. Anti‑goals (failure even if it "works")

- Audible delay vs video in reels (> ~100 ms on LAN).
- Dropouts, clicks, or a session restart when the network path changes.
- Noticeable phone battery drain or heat while streaming idle silence.
- Requiring the user to type IP addresses or edit config files.
- Audio or notification content readable by anyone else (incl. our relay servers).
- An app that HyperOS/MIUI silently kills in the background.

## 5. Hard platform constraints (verified facts)

- **AudioPlaybackCapture** (Android 10+) captures only usages `MEDIA`, `GAME`, `UNKNOWN`. Notification,
  ringtone, alarm and voice‑call audio are not capturable → covered by mirroring (§7.4) instead.
- Apps can opt out (`allowAudioPlaybackCapture=false`, some DRM/banking apps). UI must explain silence
  for those apps rather than look broken.
- Capture needs a **MediaProjection consent dialog per session** (Android 14 tokens are single‑use) and
  a foreground service of type `mediaProjection` with a persistent notification and status‑bar cast
  indicator. Design so **one consent lasts the whole session**, including link switches; start via a
  Quick Settings tile / notification action in one tap.
- HyperOS/MIUI aggressive background killing → onboarding must guide Autostart + "No restrictions"
  battery setting; service must be resilient.
- Google Play policy: declarations required for `mediaProjection` FGS, `NotificationListenerService`,
  and `READ_PHONE_STATE`/`ANSWER_PHONE_CALLS`. `READ_CALL_LOG` (needed for the caller number from
  `TelephonyCallback`) is restricted on Play → caller name/number comes from the dialer's incoming‑call
  notification via the notification listener instead (§7.4).
- PC: Ubuntu 26.04, GNOME on Wayland, PipeWire 1.6 + WirePlumber. **No Bluetooth adapter.** Wi‑Fi only.
  So "Bluetooth" in v1 means Bluetooth tethering only on PCs that have an adapter; not testable on the
  owner's PC.
- Every supported link (router Wi‑Fi, phone hotspot, USB tethering, BT tethering) is an IP network →
  one transport, multiple paths.

## 6. Approaches considered

| | Approach | Trade‑off |
|---|---|---|
| **A (chosen)** | **One shared Rust core** (protocol, crypto, QUIC transport, Opus, jitter buffer, path switching) used by the Linux app directly and by Android through UniFFI/JNI; Kotlin does UI + capture + system integrations. | Single source of truth, lowest latency, relay reuses the code. Cost: Android build needs NDK + cargo‑ndk. |
| B | Kotlin‑native protocol on Android, Rust on PC (protocol written twice). | Simplest Android build, but two implementations drift; bad for an evolving product. |
| C | WebRTC on both sides. | NAT traversal/crypto/Opus for free, but tuned for voice (100–200 ms), heavy binaries, hard to tune for headset‑grade audio. |

The owner picked **A**.

## 7. Architecture

### 7.1 Repository layout (monorepo)

```
core/        Rust crate `hb-core` — protocol, sessions, transport, audio codec, jitter buffer, discovery, pairing
core-ffi/    UniFFI bindings exposing hb-core to Kotlin (built with cargo-ndk for arm64-v8a, x86_64)
desktop/     Rust egui/eframe Linux app — receiver, player, tray, toasts, settings
android/     Kotlin/Compose app — capture service, notification & call watchers, UI
server/      Rust (axum) — accounts, devices, pairing, rendezvous; relay service
proto/       Wire format definitions + versioning notes
docs/        Specs and plans
```

### 7.2 Audio pipeline

- Android: `AudioRecord` with `AudioPlaybackCaptureConfiguration` → 48 kHz stereo PCM16 → passed to
  hb‑core in 10 ms (480‑frame) blocks via a direct `ByteBuffer` (no per‑frame allocations).
- **Silence gating**: when captured audio is digital silence for > ~1 s, stop sending frames (keep‑alive
  only) to save battery/bandwidth; resume instantly.
- Codec: **Opus** (libopus), `restricted_lowdelay`/`audio` per mode; frame size 10 ms (5 ms in Low mode);
  bitrate ~160 kbps stereo on LAN/USB, 64–96 kbps over relay; in‑band FEC on lossy paths.
- Transport: audio frames as **QUIC unreliable datagrams** (sequence number + capture timestamp);
  control messages on a reliable QUIC stream.
- PC: adaptive **jitter buffer** (target ~20–40 ms on LAN, grows on jitter, shrinks when stable) +
  Opus PLC for gaps → resample/clock‑drift compensation (rubato) → **PipeWire native stream**
  (`pipewire` crate) named "Phone audio" with the phone's name/icon, so it appears in GNOME's per‑app
  volume. Output to default sink or a chosen sink.
- Latency modes: **Low** (5 ms frames, minimal buffer), **Balanced** (default), **Stable** (larger
  buffer, FEC on — for relay/bad Wi‑Fi).
- **Ducking**: when phone audio is active, PC lowers other PipeWire streams' volume by a configurable
  amount and restores after.

### 7.3 Connectivity and smart switching

- **Discovery** (LAN/hotspot/USB): mDNS service `_headsetbridge._udp` + UDP broadcast fallback; USB
  tethering (`rndis`/`ncm` interface) detected and preferred.
- **Rendezvous** (different networks): both devices keep a lightweight registration with the server;
  server exchanges candidate addresses; try UDP hole punching; fall back to **relay**.
- **Path manager** in hb‑core: gathers candidates from all interfaces, probes RTT/loss, ranks
  USB > direct LAN/hotspot > hole‑punched internet > relay, and switches using QUIC connection
  migration or a parallel standby path. The session (and the Android MediaProjection) continues; the
  jitter buffer absorbs the switch.
- Auto‑start rule: when the PC sees a paired phone on a direct path (and optionally only when the
  chosen headset is connected / PC is unlocked), it asks the phone to start; the phone starts capture
  if a session consent is live, or shows a one‑tap prompt notification.

### 7.4 Notifications and call alerts

- `NotificationListenerService` sends {app id, app label, icon (small PNG), title, text, category,
  importance} over the control stream. Respects the user's per‑app filter and Android's
  ongoing/silent flags; deduplicates updates.
- PC shows a desktop notification (freedesktop/portal) and plays a sound in the headset: a built‑in
  elegant default, per‑app custom sounds, or mute. (Whether to forward the app's actual notification
  sound file is left to the builder — see §10.)
- Calls: `TelephonyCallback` gives ringing/idle state; caller name/number is read from the system
  dialer's incoming‑call notification (falls back to "Incoming call" if unavailable) → PC shows an
  incoming‑call card and plays a ring; actions "Decline" and "Silence ringer" use `TelecomManager` (`ANSWER_PHONE_CALLS`).
  Ringtone keeps playing on the phone.

### 7.4b Multi‑device sessions

- A phone keeps one capture + one Opus encoder and fans the same encrypted datagrams out to every
  connected PC (each over its own best path).
- A PC accepts any number of phones; each gets its own jitter buffer and PipeWire stream ("Phone audio —
  <phone name>"), so mixing and per‑phone volume come for free. Notifications and call cards show which
  phone they came from.
- Users choose per pair: auto‑connect, manual, or never; and which PCs a phone streams to by default.

### 7.5 Security and privacy

- Each device has a long‑term Ed25519 identity key. **Pairing**: the PC shows a QR code (key + one‑time
  secret + candidate addresses); the phone scans it. Fallback: 6‑digit code via the account.
- QUIC/TLS 1.3 with **pinned raw public keys** of paired devices → end‑to‑end encryption on every path.
  The relay forwards ciphertext only and cannot read audio or notifications.
- Notification contents never touch our servers. Server stores only account, devices (public keys,
  names), and minimal connection metadata.

### 7.6 Online service (free)

- `server/` in Rust (axum + PostgreSQL + sqlx): auth (email one‑time code + Google sign‑in), device
  registry, pairing tickets, rendezvous API. No billing or licensing.
- `relay`: separate Rust service (QUIC, stateless forwarder, fair‑use bandwidth limits per account to keep
  hosting costs sane), horizontally scalable, deployable to regions. Relay address is configurable so
  power users can self‑host it.
- **Accounts are optional**: local pairing (QR on the same network/USB) works with no account and no
  server at all. An account is only needed for cross‑network pairing and relay.

### 7.7 UI

- **Android (Compose M3 Expressive)**: dark‑first, dynamic color with a custom brand palette.
  Screens: onboarding (permissions with clear explanations + HyperOS battery guide), Home (big
  animated connect button, live level meter, current path chip "USB · 8 ms" / "Wi‑Fi · 14 ms" /
  "Relay · 60 ms", now‑playing app), Apps (per‑app capture/notification toggles), Rules, Devices,
  Account, Settings. Quick Settings tile, rich foreground notification with actions.
- **Linux (egui)**: custom theme matching the Android brand, frameless rounded window, smooth animations;
  Home (phone card with battery/path/latency, waveform meter, volume, mode selector), Notifications
  history, Devices/Pairing (QR), Rules, Account. Multiple phones shown as stacked cards with per‑phone volume. Tray icon with quick toggle; runs at login (XDG
  autostart); small idle footprint.
- Mock‑ups to be reviewed with the owner before UI implementation.

### 7.8 Distribution and supported setups

- Android: Google Play (plus direct APK on the website). minSdk 29 (capture API), target latest.
- Linux: Flatpak (Flathub), `.deb`, AppImage, AUR. Requires **PipeWire** (PulseAudio‑only systems
  unsupported). Tested on GNOME and KDE, Wayland and X11. Tray via StatusNotifierItem (GNOME needs the
  AppIndicator extension, shipped by Ubuntu). Flatpak gets access to the PipeWire socket so ducking
  works; if ducking is unavailable, the feature hides itself.
- Server: containers.

## 8. Testing and quality bars

- hb‑core: unit tests for protocol, jitter buffer, path ranking; a loopback/netem harness that injects
  delay, jitter, loss, and path switches and asserts no gaps beyond PLC and bounded latency.
- Latency measurement tool (click track captured on phone → timestamp at PC output) — targets:
  LAN ≤ 60 ms, USB ≤ 40 ms, relay ≤ 150 ms.
- Battery: < ~4 %/hour while streaming on the POCO X4 GT; near zero when silence‑gated.
- Android instrumented tests for permission flows; screenshot tests (Roborazzi, as Orion does).

## 9. Delivery phases

0. **Spike** (throwaway): prove capture on the POCO X4 GT and stream raw Opus over UDP to the PC;
   measure latency. Also validates HyperOS behavior.
1. **Core + LAN MVP**: hb‑core, desktop receiver/player, Android capture service, manual pairing.
2. **Smart connectivity**: discovery, QR pairing, USB/hotspot preference, seamless path switching.
3. **Notifications & call alerts**.
4. **UI polish & rules**: full Compose and egui UIs, tray, QS tile, ducking, per‑app rules, latency modes.
5. **Multi‑device**: many phones → one PC mixing, one phone → many PCs fan‑out.
6. **Online service**: server, accounts, rendezvous + hole punching + relay.
7. **Release** (everything together, one public launch): store listings, policy declarations,
   packaging, website, crash reporting.

**Go/no‑go after phase 0:** ≤ 60 ms on LAN → proceed as designed. 60–100 ms → proceed, target relaxed
to 100 ms. > 150 ms → stop and rethink the capture path before building further.

## 10. Left to the builder

- Exact crates/versions (quinn, opus binding, mdns‑sd, pipewire, uniffi, rubato, notify‑rust, etc.).
- Wire‑format details and versioning scheme.
- Jitter‑buffer algorithm specifics, Opus tuning values.
- Whether to forward the phone's actual notification sound file vs. mapped PC sounds (default: mapped
  sounds; forwarding is a nice‑to‑have).
- Server hosting provider and deployment tooling.
- Development toolchain installation on the PC (JDK, Android SDK/NDK, cargo‑ndk, adb).

## 11. Decisions from the owner

- Calls: no call audio in v1; ring alert + caller card instead.
- Approach A (shared Rust core).
- **Completely free**, no paid features at all.
- **Everything ships in the first public release** (local + online service + multi‑device).
- **Many‑to‑many devices**: many phones → one PC and one phone → many PCs.

## 12. Calls made by Claude (check these)

- Caller name/number from the dialer notification, not `READ_CALL_LOG` (keeps the Play build approvable).
- Accounts optional; local pairing works with no server.
- Fair‑use relay limits + self‑hostable relay (free service still costs hosting money).
- Linux support matrix: PipeWire required; GNOME + KDE; Wayland + X11.
- Go/no‑go latency thresholds after the spike.
- Claude builds it, phases in order, no fixed deadline.
