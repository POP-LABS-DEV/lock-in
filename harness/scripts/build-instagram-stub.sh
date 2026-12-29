#!/usr/bin/env bash
# Tiny com.instagram.android APK so the startup bundle can be opened on the emulator.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
harness_dir=$(cd "$script_dir/.." && pwd)
src="$harness_dir/fixtures/instagram-stub"
out="$harness_dir/out/instagram-stub.apk"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [[ -z "${ANDROID_HOME:-}" && -d "$HOME/Android/Sdk" ]]; then
  export ANDROID_HOME="$HOME/Android/Sdk"
fi
bt="$ANDROID_HOME/build-tools/35.0.0"
platform="$ANDROID_HOME/platforms/android-35/android.jar"
if [[ ! -x "$bt/aapt2" || ! -f "$platform" ]]; then
  echo "android sdk 35 not found under ${ANDROID_HOME:-unset}" >&2
  exit 1
fi

mkdir -p "$work/classes" "$(dirname "$out")"
javac --release 17 -classpath "$platform" -d "$work/classes" "$src/MainActivity.java"
"$bt/d8" --lib "$platform" --output "$work" "$work/classes/com/instagram/android/MainActivity.class"
"$bt/aapt2" link -o "$work/unsigned.apk" -I "$platform" --manifest "$src/AndroidManifest.xml" \
  --min-sdk-version 30 --target-sdk-version 35
(
  cd "$work"
  jar uf unsigned.apk classes.dex
)
"$bt/zipalign" -f 4 "$work/unsigned.apk" "$work/aligned.apk"
keystore="$harness_dir/out/instagram-stub.keystore"
if [[ ! -f "$keystore" ]]; then
  keytool -genkeypair -keystore "$keystore" -storepass android -keypass android \
    -alias stub -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Lock-In harness stub"
fi
"$bt/apksigner" sign --ks "$keystore" --ks-pass pass:android --key-pass pass:android \
  --out "$out" "$work/aligned.apk"
echo "$out"
