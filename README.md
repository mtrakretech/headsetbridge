# HeadsetBridge

Hear your Android phone through your PC's headset — and your PC through your phone.
Free and open source, no accounts, no cloud: everything stays on your own network.

## What it does

- **Phone → PC:** the phone's sound (music, videos, games) plays in the PC's headset with
  a few milliseconds of delay. The phone can stay silent meanwhile.
- **PC → phone:** play the PC's sound on the phone instead, with the PC going quiet.
- **Notifications and calls** from the phone show on the PC, with a chime or a ring in the
  headset.
- **Media controls both ways:** play/pause, next, previous, seek, and the PC's volume from
  the phone.
- **Smart pause:** when one side starts playing, the other pauses and resumes after.
- **Many phones, many PCs:** pair as many as you like; each phone has its own volume.
- **Kurdish, Arabic and Persian** text shows correctly.
- **Updates** from this repository's releases, checked against SHA-256 checksums.

## Install

Download from [Releases](../../releases/latest):

- `HeadsetBridge-<version>.apk` for Android 10 or newer.
- `hb-desktop-linux-x86_64` for Linux with PipeWire (Ubuntu 22.04+, Fedora, Arch…).
  `chmod +x` it and run it; it adds itself to your app menu.

Phone and PC on the same Wi-Fi find each other by themselves. Approve the phone on the PC
the first time.

## Build

See [docs/dev-setup.md](docs/dev-setup.md). Tests: `cargo test --workspace` and
`cd android && ./gradlew testDebugUnitTest`.

## Licence

MIT, see [LICENSE](LICENSE). The bundled Noto Sans Arabic font is under the SIL Open Font
Licence ([desktop/assets/fonts/OFL.txt](desktop/assets/fonts/OFL.txt)).
