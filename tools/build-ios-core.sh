#!/usr/bin/env bash
# Builds hb-core-ffi for iPhone + simulator as ios/HbCore.xcframework and generates the
# Swift bindings into ios/Generated. Needs a Mac with Xcode.
set -euo pipefail
cd "$(dirname "$0")/.."
export IPHONEOS_DEPLOYMENT_TARGET=16.0
for t in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo build -p hb-core-ffi --lib --release --target "$t"
done
rm -rf ios/Generated ios/HbCore.xcframework
cargo run -q -p hb-core-ffi --bin uniffi-bindgen -- generate \
  --library target/aarch64-apple-ios/release/libhb_core_ffi.a --language swift --out-dir ios/Generated
mkdir -p ios/Generated/headers
mv ios/Generated/*.h ios/Generated/headers/
cat ios/Generated/*.modulemap > ios/Generated/headers/module.modulemap
rm ios/Generated/*.modulemap
xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libhb_core_ffi.a -headers ios/Generated/headers \
  -library target/aarch64-apple-ios-sim/release/libhb_core_ffi.a -headers ios/Generated/headers \
  -output ios/HbCore.xcframework
echo "ios/HbCore.xcframework ready"
