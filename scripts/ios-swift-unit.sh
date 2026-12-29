#!/usr/bin/env bash
# Host unit tests for Foundation-only iPhone mapping, Safari JSON, heartbeat,
# and App Group file loading. Does not grant Screen Time or start a tunnel.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT/app/packages/lockin_enforcer/ios/Classes"
OUT="${TMPDIR:-/tmp}/lockin-ios-swift-unit"
mkdir -p "$OUT"
swiftc -parse-as-library -o "$OUT/ios-swift-unit" \
  "$SRC/ProtoWalk.swift" \
  "$SRC/ProtoWire.swift" \
  "$SRC/IosHeartbeat.swift" \
  "$SRC/IosContentBlocker.swift" \
  "$SRC/PolicyFiles.swift" \
  "$SRC/TunnelFilesIos.swift" \
  "$ROOT/scripts/ios-swift-unit.swift"
"$OUT/ios-swift-unit"
