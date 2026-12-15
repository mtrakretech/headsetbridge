# HeadsetBridge

Hear your phone through your PC's headset, and your PC through your phone.
Free and open source, no accounts, no cloud: everything stays on your own network.

| | Linux | Windows | Android | iPhone |
|---|:-:|:-:|:-:|:-:|
| App | PC app | PC app | Phone app | Phone app |
| Download | Releases | Releases | Releases (APK) | TestFlight |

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
- **Auto-connect:** the phone finds its paired PC by itself, even after the PC's address
  changes. Optionally it starts streaming as soon as the app opens (Android asks you to
  confirm capture; iPhone needs one tap on Start Broadcast).
- **Live sound animation** in five styles: Bars, Equalizer, Ribbon, Dots, Orb.
- **Your look:** themes, colours, corner roundness, font (Inter, System, Ubuntu, Mono) and
  interface size. On the PC, `Ctrl +`, `Ctrl -` and `Ctrl 0` zoom in, out and reset.
- **Kurdish, Arabic and Persian** text shows correctly.
- **Updates** from this repository's releases. PC updates are verified against signed
  SHA-256 checksums; Android's own installer checks the app signature.

## Install

Download from [Releases](../../releases/latest):

| Platform | File | Notes |
|---|---|---|
| Android 10+ | `HeadsetBridge-<version>.apk` | Allow installs from your browser or file manager once. |
| iPhone | TestFlight | Updates arrive through TestFlight. |
| Linux (PipeWire) | `hb-desktop-linux-x86_64` | `chmod +x` it and run it; it adds itself to your app menu. Ubuntu 22.04+, Fedora, Arch. |
| Windows 10/11 | `hb-desktop-windows-x86_64.exe` | Windows may warn about an unsigned app: choose More info, then Run anyway. |

## Connect a phone

1. Open HeadsetBridge on the PC, then on the phone (same Wi-Fi, hotspot or USB tethering).
2. Pick the PC in the phone's **PCs** tab. If it does not appear, type one of the
   addresses shown on the PC's Home page. They are labelled Wi-Fi, Ethernet cable, USB
   tethering or VPN: use the one that matches how the phone is connected.
3. Approve the 6-digit code on the PC. Next time it connects by itself.
4. Tap the big button on the phone to start streaming.

### Can't connect?

- Both devices must be on the same network. Guest Wi-Fi and "client isolation" block it.
- The PC listens on **UDP 47820** and announces itself with mDNS (UDP 5353).
- **Windows:** allow HeadsetBridge in the firewall on *Private* networks and set your
  Wi-Fi profile to Private. The Home page has buttons that open both settings.
- **Android:** allow notification access (for notifications and calls) and, if the sound
  stops after a while, exempt the app from battery optimisation.
- **iPhone:** Local Network must be on in iPhone Settings for HeadsetBridge.

## Privacy and security

- Audio, notifications and controls travel over QUIC with TLS 1.3, only on your local
  network. Nothing goes to any server; the only outside request is the update check to
  GitHub (switch it off in Settings).
- Each device has its own key. A phone must be approved on the PC with a matching code
  before it can play; both sides then pin each other's certificate.
- Settings, keys and paired devices live in `~/.config/HeadsetBridge` on Linux and in your
  user profile on Windows.

## Build

See [docs/dev-setup.md](docs/dev-setup.md). Tests: `cargo test --workspace` and
`cd android && ./gradlew testDebugUnitTest`.
Releases: run `tools/release.sh X.Y.Z` on `main`. It bumps the version, runs the tests,
pushes and tags; the Release workflow then builds Linux, Windows and the signed APK and
publishes them with a signed `SHA256SUMS`. One-time setup: add the update signing key as the
repository secret `HB_UPDATE_KEY` (`gh secret set HB_UPDATE_KEY < key.pem`); without it the
release is unsigned and PC apps refuse to install it.

## Licence

MIT, see [LICENSE](LICENSE). The bundled Inter and Noto Sans Arabic fonts are under the
SIL Open Font Licence ([desktop/assets/fonts/OFL.txt](desktop/assets/fonts/OFL.txt)); icons
from Lucide are under the ISC licence.
