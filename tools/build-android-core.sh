#!/usr/bin/env bash
# Builds hb-core-ffi for Android and generates the Kotlin bindings.
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort -V | tail -1)}"
PROFILE="${1:-release}"
cargo ndk -t arm64-v8a -t x86_64 -P 29 -o android/app/src/main/jniLibs build -p hb-core-ffi --lib --profile "$PROFILE"
cargo build -p hb-core-ffi --lib
cargo run -q -p hb-core-ffi --bin uniffi-bindgen -- generate --library target/debug/libhb_core_ffi.so --language kotlin --out-dir android/app/src/main/java --no-format
echo "jniLibs: $(ls android/app/src/main/jniLibs)"
