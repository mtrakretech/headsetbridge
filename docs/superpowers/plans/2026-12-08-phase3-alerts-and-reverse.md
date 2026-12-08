# Alerts, Now Playing and PC → Phone Audio — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:executing-plans.

**Goal:** Make every phone sound reach the PC (media as audio; notifications and calls as alerts the PC
plays in the headset), let the phone go fully silent, add the reverse direction (PC sound on the phone with
the PC silent), and give both apps more control and a nicer, customizable look.

**Spec:** `docs/superpowers/specs/2026-12-08-phone-audio-to-pc-headset-design.md` goals 2 (notification
mirroring), 3 (incoming-call alert), 6 (volume both sides), 8 (UI). Owner request 2026-12-08: "all sound
silent on phone, hear only from PC, and vice versa for PC", "more features", "improve UI and colors".

**Platform facts (verified):**
- Android cannot capture notification/ring audio (playback capture allows MEDIA/GAME/UNKNOWN only). So
  notifications and calls travel as events; the PC plays its own chime/ring in the headset.
- PipeWire sink monitors keep the signal when the sink is muted (tested: peak 259 muted and unmuted), so
  "PC silent, sound on phone" = mute default sink + capture its monitor.

## Global Constraints
- New `ControlMsg` variants appended at the end; protocol stays `hb/1`.
- Phone needs user-granted Notification access (listener) and, for silencing ring/notification volume,
  Do Not Disturb access; every feature degrades gracefully without them.
- Alarms are never silenced (safety).
- A phone that is receiving PC audio is muted in the PC mix (no echo loop).

## Review Focus
1. Echo loop: phone streams to PC while PC streams to that phone → the PC must not send the phone's own audio back.
2. PC sink mute is restored when PC→phone stops, the phone disconnects, or the PC app exits.
3. Phone volumes (music, notification, ring) restored after streaming or a crash.
4. Notification text never logged on the PC; desktop notification optional.
5. Call ring on the PC stops when the call notification goes away (answered/declined), max 45 s.

---

### Task 1: Core protocol + phone playback buffer
- `ControlMsg::{Notify{id,app,title,text,call}, NotifyRemoved{id}, NowPlaying{app,title,artist,playing},
  MediaCommand{cmd: MediaCmd}, Battery{percent,charging}, RequestPcAudio{on}, PcStreamStart{config}, PcStreamStop}`.
- `ReceiverEvent::{Notify{fp,..}, NotifyRemoved{fp,id}, NowPlaying{fp,..}, Battery{fp,..}, RequestPcAudio{fp,on}}`;
  `ReceiverServer::send_datagram(fp, Bytes)`.
- `session::Playback` (jitter buffer + Opus decoder): `push(pkt, arrival_us)`, `pull(&mut [i16]) -> usize`.
- Phone session: reads PC datagrams into Playback after `PcStreamStart`; forwards `MediaCommand` and
  `PcStreamStart/Stop` to the supervisor; supervisor `send_control`, `pull_pc_audio`, `inbox()`.
- Tests: `playback_decodes_pushed_frames`, `playback_underrun_gives_silence`, loopback `notify_reaches_pc`,
  `pc_audio_stream_reaches_phone`, `media_command_reaches_phone`.

### Task 2: PC alerts, now playing, battery, PC → phone
- `alerts.rs`: chime + ring synthesized, played on a "HeadsetBridge alerts" PipeWire stream; desktop
  notification over D-Bus. Tests: `chime_is_short_and_bounded`, `ring_pattern_repeats`.
- `pc_capture.rs`: capture default-sink monitor, Opus-encode, send to the phone; mute sink while active and
  restore. Settings: `mute_pc_while_sending` (true), `notify_desktop` (true), `notify_sound` (true), `ring_on_calls` (true).
- Hub: route new events, `HubCmd::{Media(fp,cmd), PcToPhone(fp,bool)}`; mute that phone's pipeline while it receives.

### Task 3: Phone listener, silence-all, playback, battery
- `NotifyListener` (NotificationListenerService): forward posted/removed notifications (not ours, not ongoing
  except calls), media session now-playing, execute MediaCommand.
- PrivacyGuard: "silence everything" also parks NOTIFICATION, RING, SYSTEM (if DND access) — never ALARM.
- PC audio player: AudioTrack pulling PCM via JNI `NativeAudio.pullPcm`.
- Battery updates on change.
- Tests (Robolectric): `silenceAllParksAndRestoresEveryStream`, `alarmNeverTouched`, `notificationFilter`.

### Task 4: UI and colors
- Phone: bottom navigation (Home / Devices / Settings), accent picker (5 palettes + wallpaper on Android 12+),
  permission cards with one-tap grants, PC-audio toggle, now-playing mirror.
- PC: accent picker, Notifications page (last 50), now-playing card with prev/play/next, battery chip,
  "Send PC sound to this phone" toggle.

### Task 5: Build, install, on-device verification.
