#!/usr/bin/env bash
# Build the harness-flavor debug APK and copy it to harness/out.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
app="$root/app/apps/lockin"
enforcer="$root/app/packages/lockin_enforcer"
out="$root/harness/out/lockin-v2-harness.apk"
built="$app/build/app/outputs/flutter-apk/app-harness-debug.apk"

# `just app build` generates Kotlin before the APK: proto, then `just core build`
# (host lib, cargo-ndk jniLibs, uniffi-bindgen), then Pigeon. Flutter does not
# do that itself, and the enforcer does not compile without the UniFFI sources.
just --justfile "$root/justfile" --working-directory "$root" proto-build
just --justfile "$root/justfile" --working-directory "$root" core-build
(cd "$enforcer" && mise exec -- dart run pigeon --input pigeons/enforcer_api.dart)

mkdir -p "$(dirname "$out")"
(cd "$app" && mise exec -- flutter build apk --debug --flavor harness)
cp "$built" "$out"
echo "$out"
