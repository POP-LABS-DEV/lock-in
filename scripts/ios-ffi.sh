#!/usr/bin/env bash
# Build lockin-ffi for iOS device + simulator and emit UniFFI Swift bindings.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PROTOC="${PROTOC:-/opt/homebrew/bin/protoc}"
# Keep UniFFI checksum symbols: the workspace release profile strips by default.
export CARGO_PROFILE_RELEASE_STRIP=false
rustup target add aarch64-apple-ios aarch64-apple-ios-sim >/dev/null
cargo build -q -p lockin-ffi --release --target aarch64-apple-ios-sim
cargo build -q -p lockin-ffi --release --target aarch64-apple-ios
OUT="$ROOT/app/packages/lockin_enforcer/ios"
mkdir -p "$OUT/Classes" "$OUT/Frameworks" "$OUT/Headers"
cargo run -q -p uniffi-bindgen -- generate --no-format \
  --library "$ROOT/target/aarch64-apple-ios-sim/release/liblockin_ffi.a" \
  --language swift --out-dir "$OUT/Classes"
# Pigeon DeviceApi also generates WgFile. Keep the UniFFI record under a distinct name.
python3 - <<'PY'
from pathlib import Path
p = Path("app/packages/lockin_enforcer/ios/Classes/lockin_ffi.swift")
text = p.read_text()
text = text.replace("ParsedWgFile", "ParsedLockinWgFile")
text = text.replace("WgFile", "LockinWgFile")
p.write_text(text)
PY
cp "$OUT/Classes/lockin_ffiFFI.h" "$OUT/Headers/"
cp "$OUT/Classes/lockin_ffiFFI.modulemap" "$OUT/Headers/module.modulemap"
rm -rf "$OUT/Frameworks/lockin_ffi.xcframework"
xcodebuild -create-xcframework \
  -library "$ROOT/target/aarch64-apple-ios/release/liblockin_ffi.a" -headers "$OUT/Headers" \
  -library "$ROOT/target/aarch64-apple-ios-sim/release/liblockin_ffi.a" -headers "$OUT/Headers" \
  -output "$OUT/Frameworks/lockin_ffi.xcframework"
echo "ios-ffi: xcframework ready"
