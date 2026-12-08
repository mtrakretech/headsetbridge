# Handy Release (Phase 2a + 4a) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans. Steps use checkbox syntax.

**Goal:** Make the app pair hands-free and work from one tap, with controls on both sides and a real design.

**Spec:** `docs/superpowers/specs/2026-12-08-phone-audio-to-pc-headset-design.md` (§2 goals 4–6, 8; §7.3 discovery;
§7.7 UI). Owner request 2026-12-08 adds: privacy mode (phone stays silent while streaming) and two-way
auto-pause (phone audio pauses PC media; PC media pauses phone media).

**Architecture:** New control messages travel on the existing reliable QUIC stream. The PC advertises over
mDNS; the phone discovers with NsdManager and reconnects to the same PC (by fingerprint) when its IP changes.
Auto-pause uses MPRIS on Linux (D-Bus, zbus) and Android audio focus on the phone.

## Global Constraints
- Protocol stays `hb/1`; new `ControlMsg` variants are appended at the end of the enum (postcard tags).
- No new permissions beyond: CHANGE_WIFI_MULTICAST_STATE, RECEIVE_BOOT_COMPLETED is NOT added (consent is per session).
- Everything free; no accounts in this release.
- PC config lives in `config_dir()`; phone settings in SharedPreferences "settings".

## Review Focus
1. PC IP changes (DHCP) → phone finds the same PC by fingerprint over mDNS and reconnects without re-pairing.
2. Privacy mode on → phone speaker silent, PC still gets audio; volume restored when streaming stops or the app dies.
3. Auto-pause must never loop (phone pauses PC, PC resumes → phone pauses…): PC only resumes players it paused itself.
4. Multicast blocked (hotspot / AP isolation) → manual address entry still works.
5. Tray unavailable (no AppIndicator) → window app still works; closing hides only when tray exists.

---

### Task 1: Core control messages and PC→phone channel
- `ControlMsg::{RemoteVolume{volume:f32}, RemoteMute{muted:bool}, PcAudio{playing:bool}, PhoneAudio{playing:bool}}`
  appended. `ReceiverEvent::{RemoteVolume{fp,volume}, RemoteMute{fp,muted}}`.
- `ReceiverServer::send_to(fp, ControlMsg)` (per-connection mpsc registry); `ReceiverServer::broadcast(ControlMsg)`.
- Sender: `SenderSupervisor::send_control(ControlMsg)`; incoming `PcAudio` surfaces as a watch channel `pc_audio()`.
- FFI: `HbSender.setRemoteVolume(f32)`, `setRemoteMute(bool)`, listener `onPcAudio(playing)`.
- Tests (loopback): `remote_volume_reaches_pc`, `pc_audio_reaches_phone`.

### Task 2: PC discovery advertising (mDNS)
- `desktop/src/discovery.rs`: mdns-sd daemon registers `_headsetbridge._udp.local.` on the bound port, TXT
  `fp=<hex>`, `name=<pc name>`, `v=1`.
- Test: `advertised_service_is_browsable` (browse on loopback daemon, find own fp).

### Task 3: PC media auto-pause (MPRIS)
- `desktop/src/media.rs`: list `org.mpris.MediaPlayer2.*`, read `PlaybackStatus`, `Pause`/`Play`.
- Policy (pure, unit-tested `AutoPause`): phone audio starts → pause playing PC players, remember them;
  phone silent ≥ 3 s → resume only remembered players. PC player Playing that we did not pause → tell phones
  `PcAudio{playing:true}`. Tests: `pauses_then_resumes_only_its_own`, `no_loop_when_user_resumes`.

### Task 4: PC autostart, tray, settings
- XDG autostart file toggle (`~/.config/autostart/headsetbridge.desktop`), `--minimized` flag.
- ksni tray: Show / Mute all / Quit. Close-to-tray when tray is up.
- Settings: auto-pause PC media, pause phone when PC plays, autostart, start minimized, output volume per phone, mute per phone, forget phone.
- Tests: `autostart_file_roundtrip`, settings serde defaults.

### Task 5: PC UI redesign (egui)
- Dark brand theme, sidebar (Home / Devices / Settings), phone cards with live level meter, volume, mute,
  latency chip; pairing dialog styled; empty state with addresses and "waiting for phones" animation.

### Task 6: Phone features
- Settings store (privacy mode, auto-pause phone when PC plays, auto-connect, latency mode).
- Discovery: NsdManager + multicast lock; list of found PCs; saved PC re-resolved by fingerprint.
- Privacy mode: save STREAM_MUSIC volume, set 0 while streaming, restore on stop/destroy.
- Audio focus on `PcAudio{playing:true}` (AUDIOFOCUS_GAIN_TRANSIENT), abandon on false.
- Remote volume/mute controls; notification actions (Mute / Stop); Quick Settings tile (start/stop).
- Tests (Robolectric): settings store defaults/persistence; `VolumeGuard` saves and restores.

### Task 7: Phone UI redesign (Compose M3)
- Dark-first brand palette + dynamic color; Home hero card (animated connect state), PC discovery list,
  controls card (volume, mute, privacy), latency segmented, settings screen.

### Task 8: Build, install, on-device verification with the owner.
