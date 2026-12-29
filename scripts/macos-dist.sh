#!/usr/bin/env bash
# Collect Mac build artifacts into dist/macos and ad-hoc sign them.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DIST="$ROOT/dist/macos"
PROFILE="${RELEASE:-}"
TARGET="debug"
if [[ "$PROFILE" == 1 ]]; then
  TARGET="release"
fi
mkdir -p "$DIST/bin"
APP_SRC="$ROOT/app/apps/lockin/build/macos/Build/Products"
copy_app() {
  local src="$1"
  [[ -d "$src" ]] || return 1
  rm -rf "$DIST/Lock-In.app"
  cp -R "$src" "$DIST/Lock-In.app"
}
copy_app "$APP_SRC/Debug/Lock-In.app" \
  || copy_app "$APP_SRC/Release/Lock-In.app" \
  || copy_app "$APP_SRC/Release/lockin.app" \
  || copy_app "$APP_SRC/Debug/lockin.app" \
  || true
for bin in lockind-macos lockind-watchdog-macos lockin-native-host-macos; do
  if [[ -f "$ROOT/target/$TARGET/$bin" ]]; then
    cp "$ROOT/target/$TARGET/$bin" "$DIST/bin/$bin"
  elif [[ -f "$ROOT/target/debug/$bin" ]]; then
    cp "$ROOT/target/debug/$bin" "$DIST/bin/$bin"
  fi
done
if [[ -f "$ROOT/target/macos-native/lockin-macos-host" ]]; then
  cp "$ROOT/target/macos-native/lockin-macos-host" "$DIST/bin/lockin-macos-host"
  cp "$ROOT/target/macos-native/lockin-macos-host" "$DIST/lockin-macos-host"
fi
if [[ -f "$ROOT/target/macos-native/lockin-macos-auth" ]]; then
  cp "$ROOT/target/macos-native/lockin-macos-auth" "$DIST/bin/lockin-macos-auth"
fi
mkdir -p "$DIST/extensions"
if [[ -f "$ROOT/app/apps/lockin/android/app/src/main/assets/lockin-firefox.xpi" ]]; then
  cp "$ROOT/app/apps/lockin/android/app/src/main/assets/lockin-firefox.xpi" "$DIST/extensions/lockin-firefox.xpi"
fi
if [[ -d "$ROOT/extensions/.output/chrome-mv3" ]] && command -v python3 >/dev/null 2>&1; then
  python3 "$ROOT/scripts/pack-crx3.py" \
    --dir "$ROOT/extensions/.output/chrome-mv3" \
    --key "$ROOT/extensions/.local-crx.pem" \
    --out "$DIST/extensions/lockin-chromium.crx" \
    --id-out "$DIST/extensions/lockin-chromium.id" \
    --version-out "$DIST/extensions/lockin-chromium.version" || true
fi
if [[ -f "$DIST/bin/lockind-macos" ]]; then
  cp "$DIST/bin/lockind-macos" "$DIST/lockind-macos"
fi
FFI_DYLIB=""
for candidate in \
  "$ROOT/target/debug/liblockin_ffi.dylib" \
  "$ROOT/target/aarch64-apple-darwin/debug/liblockin_ffi.dylib" \
  "$ROOT/target/release/liblockin_ffi.dylib" \
  "$ROOT/target/aarch64-apple-darwin/release/liblockin_ffi.dylib"; do
  if [[ -f "$candidate" ]]; then
    FFI_DYLIB="$candidate"
    break
  fi
done
if [[ -n "$FFI_DYLIB" && -d "$DIST/Lock-In.app/Contents" ]]; then
  mkdir -p "$DIST/Lock-In.app/Contents/Frameworks" "$DIST/Lock-In.app/Contents/MacOS"
  cp "$FFI_DYLIB" "$DIST/Lock-In.app/Contents/Frameworks/liblockin_ffi.dylib"
  cp "$FFI_DYLIB" "$DIST/Lock-In.app/Contents/MacOS/liblockin_ffi.dylib"
  cp "$FFI_DYLIB" "$DIST/liblockin_ffi.dylib"
fi
cp "$ROOT/scripts/macos-install.sh" "$DIST/install.sh"
cp "$ROOT/crates/lockin-macos/packaging/RECOVERY.md" "$DIST/RECOVERY.md"
mkdir -p "$DIST/safari"
cp -R "$ROOT/crates/lockin-macos/safari/." "$DIST/safari/"
cat > "$DIST/README-INSTALL.txt" <<'EOF'
Lock-In for macOS
-----------------

Install
  just macos install
  or: ./install.sh

This copies Lock-In.app to ~/Applications/Lock-In.app and binaries to
~/Library/Lock-In/bin, then writes a LaunchAgent you can load:

  launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.lockin.lockind.plist

Permissions
  Accessibility     System Settings → Privacy & Security → Accessibility
                    Needed to read window titles and hide blocked apps.
  Screen Recording  System Settings → Privacy & Security → Screen Recording
                    Needed for screen watch. Missing permission stays degraded.
  Location          Allow when Lock-In asks. Place rules stay off until then.

Tunnel (utun + pf)
  Opening utun needs root. Dev installs can start the tunnel with:

    sudo /Library/Lock-In/bin/lockind-macos --production

  pf rules load into nested anchor com.apple/lockin (default pf.conf already
  evaluates com.apple/*). DNS is pointed at 10.7.0.1 so queries enter utun.
  Port 53 is not blocked on every interface.
  Production tunnel: sudo /Library/Lock-In/bin/lockind-macos --production

Safari
  Enable the Lock-In Safari extension after installing the containing app.
  Unsigned Safari extensions need Safari → Settings → Advanced →
  Show features for web developers, then Allow unsigned extensions.
  A paid Apple Developer entitlement is required to ship a Mac App Store
  Safari extension; this build documents that and still writes the projection.

Signing
  If no Developer ID is present, binaries are ad-hoc signed with codesign -s -.

Recovery
  See RECOVERY.md. Hardening is scoped to Lock-In launchd jobs and policy files.
EOF
IDENTITY="${LOCKIN_MAC_IDENTITY:-}"
if [[ -z "$IDENTITY" ]]; then
  IDENTITY="$(security find-identity -v -p codesigning 2>/dev/null | awk -F '"' '/Developer ID Application/ { print $2; exit }')"
fi
ENTITLEMENTS="$ROOT/app/apps/lockin/macos/Runner/Release.entitlements"
sign() {
  local path="$1"
  [[ -e "$path" ]] || return 0
  if [[ -n "$IDENTITY" ]]; then
    if [[ "$path" == *.app ]]; then
      codesign --force --deep --options runtime --timestamp --entitlements "$ENTITLEMENTS" -s "$IDENTITY" "$path"
    else
      codesign --force --options runtime --timestamp -s "$IDENTITY" "$path"
    fi
  else
    codesign --force --deep -s - "$path"
  fi
}
sign "$DIST/Lock-In.app/Contents/Frameworks/liblockin_ffi.dylib"
sign "$DIST/Lock-In.app/Contents/MacOS/liblockin_ffi.dylib"
sign "$DIST/Lock-In.app"
sign "$DIST/bin/lockind-macos"
sign "$DIST/bin/lockind-watchdog-macos"
sign "$DIST/bin/lockin-native-host-macos"
sign "$DIST/bin/lockin-macos-host"
sign "$DIST/bin/lockin-macos-auth"
echo "macos dist: $DIST"
