# Dev setup (verified 2026-12-08)

- Rust 1.100 (stable), targets: x86_64-unknown-linux-gnu, aarch64-linux-android, x86_64-linux-android
- cargo-ndk 4.1.2
- OpenJDK 21.0.13 (`openjdk-21-jdk`)
- PipeWire dev headers 1.6.2 (`libpipewire-0.3-dev`), clang/libclang (for pipewire-sys bindgen)
- Android SDK at `~/Android/Sdk`: platforms 35 + 36, build-tools 35/36, NDK 30.0.16248370, platform-tools (adb)
- Export for builds: `export ANDROID_HOME=~/Android/Sdk ANDROID_NDK_HOME=~/Android/Sdk/ndk/30.0.16248370`
- A phone for testing: Developer options → USB debugging + USB debugging (Security settings)
