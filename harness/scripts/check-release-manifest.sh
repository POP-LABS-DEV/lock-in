#!/usr/bin/env bash
# Exit 0 when an APK manifest has no harness component or harness meta-data.
# Exit 1 when it does. just app check does not run Gradle, so this is not on that path.
set -euo pipefail

apk="${1:?usage: check-release-manifest.sh <apk>}"
if [[ ! -f "$apk" ]]; then
  echo "missing apk: $apk" >&2
  exit 2
fi

sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
analyzer=""
if [[ -x "$sdk/cmdline-tools/latest/bin/apkanalyzer" ]]; then
  analyzer="$sdk/cmdline-tools/latest/bin/apkanalyzer"
fi

if [[ -n "$analyzer" ]]; then
  dump="$(ANDROID_HOME="$sdk" "$analyzer" manifest print "$apk")"
else
  aapt="$(find "$sdk/build-tools" -mindepth 2 -maxdepth 2 -type f -name aapt | sort -V | tail -n 1)"
  if [[ -z "$aapt" ]]; then
    echo "neither apkanalyzer nor aapt found under $sdk" >&2
    exit 2
  fi
  dump="$("$aapt" dump xmltree "$apk" AndroidManifest.xml)"
fi

if grep -q 'dev\.lockin\.v2\.harness' <<<"$dump"; then
  echo "harness marker in $apk" >&2
  exit 1
fi

echo "release manifest ok: $apk"
