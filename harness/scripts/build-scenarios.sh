#!/usr/bin/env bash
# Build the self-instrumenting scenario APK and copy it to harness/out.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
harness_dir=$(cd "$script_dir/.." && pwd)
android_dir="$harness_dir/android"
out="$harness_dir/out/lockin-v2-scenarios.apk"

if [[ -z "${ANDROID_HOME:-}" && -d "$HOME/Android/Sdk" ]]; then
  export ANDROID_HOME="$HOME/Android/Sdk"
fi
if [[ -n "${ANDROID_HOME:-}" && -z "${ANDROID_SDK_ROOT:-}" ]]; then
  export ANDROID_SDK_ROOT="$ANDROID_HOME"
fi
if [[ ! -f "$android_dir/local.properties" && -n "${ANDROID_HOME:-}" ]]; then
  printf 'sdk.dir=%s\n' "$ANDROID_HOME" > "$android_dir/local.properties"
fi

"$script_dir/build-canvas-stub.sh"
mkdir -p "$android_dir/app/src/main/assets"
cp -f "$harness_dir/out/canvas-stub.apk" "$android_dir/app/src/main/assets/canvas-stub.apk"

cd "$android_dir"
./gradlew --console=plain :app:testDebugUnitTest :app:assembleDebug

built=$(find "$android_dir/app/build/outputs/apk/debug" -name '*.apk' -type f -print -quit)
if [[ -z "${built}" || ! -f "$built" ]]; then
  echo "scenario APK was not produced" >&2
  exit 1
fi
mkdir -p "$(dirname "$out")"
cp -f "$built" "$out"
echo "$out"
