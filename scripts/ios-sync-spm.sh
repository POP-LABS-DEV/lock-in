#!/usr/bin/env bash
# Copy the CocoaPods Classes sources into the SwiftPM target. SPM cannot
# compile files outside the package root, and both registrars must host
# the same Pigeon implementations.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT/app/packages/lockin_enforcer/ios/Classes"
DST="$ROOT/app/packages/lockin_enforcer/ios/lockin_enforcer/Sources/lockin_enforcer"
mkdir -p "$DST"
# Keep PrivacyInfo.xcprivacy. Replace Swift sources with the real plugin.
find "$DST" -name '*.swift' -delete
cp "$SRC"/*.swift "$DST/"
echo "ios-sync-spm: copied $(ls "$DST"/*.swift | wc -l | tr -d ' ') Swift files"
