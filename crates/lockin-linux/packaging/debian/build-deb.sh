#!/usr/bin/env bash
# Build a Debian/Ubuntu .deb package for Lock-In v2 using dpkg-deb.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGING_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SRC="$(cd "$PACKAGING_DIR/../../.." && pwd)"
OUT_DIR=""
VERSION=""
RELEASE="1"
ARCH="amd64"
SKIP_BUILD=0

usage() {
  cat <<'EOF'
Usage: build-deb.sh [options]

Options:
  --src DIR        Repository root (default: auto-detected)
  --out-dir DIR    Output directory for .deb (default: <src>/dist/linux)
  --version VER    Package version (default: from scripts/release-version.py or PKGBUILD)
  --release REL    Debian package revision (default: 1)
  --arch ARCH      Debian architecture (default: amd64)
  --skip-build     Package already-built binaries without running cargo/make/flutter/npm
  -h, --help       Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --src) SRC="$2"; shift 2 ;;
    --out-dir) OUT_DIR="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    --release) RELEASE="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    --skip-build) SKIP_BUILD=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "build-deb.sh: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

SRC="$(cd "$SRC" && pwd)"
OUT_DIR="${OUT_DIR:-$SRC/dist/linux}"

if [[ -z "$VERSION" ]]; then
  if [[ -f "$SRC/scripts/release-version.py" ]] && command -v python3 >/dev/null 2>&1; then
    full="$(python3 "$SRC/scripts/release-version.py" --print-current)"
    VERSION="${full%%+*}"
  else
    VERSION="$(sed -n 's/^pkgver=//p' "$PACKAGING_DIR/PKGBUILD" | head -n1)"
  fi
fi

if [[ -z "$VERSION" ]]; then
  echo "build-deb.sh: could not determine package version" >&2
  exit 1
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "build-deb.sh: dpkg-deb not found (install dpkg)" >&2
  exit 1
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  (
    cd "$SRC"
    cargo build --release -p lockin-ffi
    cargo build --release -p lockin-linux --features vision
    if pkg-config --exists gtk4 gtk4-layer-shell-0; then
      make -C crates/lockin-linux/native/overlay
    fi
    if command -v wayland-scanner >/dev/null 2>&1 && pkg-config --exists wayland-client; then
      make -C crates/lockin-linux/native/grab
    fi
    if command -v flutter >/dev/null 2>&1; then
      rm -f app/apps/lockin/build/flutter_assets/fonts/MaterialIcons-Regular.otf \
            app/apps/lockin/build/linux/x64/release/bundle/data/flutter_assets/fonts/MaterialIcons-Regular.otf
      flutter_cmd=(flutter build linux --release)
      if [[ -f scripts/dev.sh ]]; then
        # shellcheck source=/dev/null
        . scripts/dev.sh
        append_update_dart_defines flutter_cmd
      fi
      (cd app/apps/lockin && "${flutter_cmd[@]}")
    fi
    if command -v npm >/dev/null 2>&1 && [[ -d extensions/node_modules ]]; then
      (cd extensions && npm run build)
    fi
  )
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
PKG_ROOT="$STAGE/lockin-v2_${VERSION}-${RELEASE}_${ARCH}"
mkdir -p "$PKG_ROOT/DEBIAN"

install -Dm755 "$SRC/target/release/lockind-v2" "$PKG_ROOT/usr/bin/lockind"
install -Dm755 "$SRC/target/release/lockind-watchdog" "$PKG_ROOT/usr/bin/lockind-watchdog"
install -Dm755 "$SRC/target/release/lockin-tray" "$PKG_ROOT/usr/bin/lockin-tray"
install -Dm755 "$SRC/target/release/lockin-native-host" "$PKG_ROOT/usr/lib/lockin/lockin-native-host"
install -Dm755 "$SRC/target/release/liblockin_ffi.so" "$PKG_ROOT/usr/lib/lockin/liblockin_ffi.so"
ln -sf /usr/bin/lockind-watchdog "$PKG_ROOT/usr/lib/lockin/lockind-watchdog"

if [[ -f "$SRC/crates/lockin-linux/native/overlay/lockin-overlay" ]]; then
  install -Dm755 "$SRC/crates/lockin-linux/native/overlay/lockin-overlay" \
    "$PKG_ROOT/usr/lib/lockin/lockin-overlay"
fi
if [[ -f "$SRC/crates/lockin-linux/native/grab/lockin-grab" ]]; then
  install -Dm755 "$SRC/crates/lockin-linux/native/grab/lockin-grab" \
    "$PKG_ROOT/usr/lib/lockin/lockin-grab"
fi
if [[ -f "$SRC/catalog/models.toml" ]]; then
  install -Dm644 "$SRC/catalog/models.toml" "$PKG_ROOT/usr/lib/lockin/models.toml"
fi
if [[ -f "$SRC/catalog/release-pubkey.txt" ]]; then
  install -Dm644 "$SRC/catalog/release-pubkey.txt" "$PKG_ROOT/usr/lib/lockin/release-pubkey.txt"
fi
if [[ -f "$PACKAGING_DIR/lockin-apply-update.sh" ]]; then
  install -Dm755 "$PACKAGING_DIR/lockin-apply-update.sh" \
    "$PKG_ROOT/usr/lib/lockin/lockin-apply-update.sh"
fi

BUNDLE="$SRC/app/apps/lockin/build/linux/x64/release/bundle"
if [[ -x "$BUNDLE/lockin" ]]; then
  install -dm755 "$PKG_ROOT/usr/lib/lockin/app"
  cp -a "$BUNDLE/." "$PKG_ROOT/usr/lib/lockin/app/"
  # Regular executable wrapper (not a symlink) so chattr +i can protect /usr/bin/lockin directly.
  install -Dm755 /dev/stdin "$PKG_ROOT/usr/bin/lockin" <<'EOF'
#!/bin/sh
exec /usr/lib/lockin/app/lockin "$@"
EOF
fi

XPI="$SRC/app/apps/lockin/android/app/src/main/assets/lockin-firefox.xpi"
if [[ -f "$XPI" ]]; then
  install -Dm644 "$XPI" "$PKG_ROOT/usr/lib/lockin/extensions/lockin-firefox.xpi"
fi

CHR_MANIFEST="$PACKAGING_DIR/native-messaging/dev.lockin.v2.native_host.chromium.json"
RENDERED_CHR="$STAGE/dev.lockin.v2.native_host.chromium.json"
cp "$CHR_MANIFEST" "$RENDERED_CHR"
if [[ -d "$SRC/extensions/.output/chrome-mv3" ]] && command -v python3 >/dev/null 2>&1; then
  CRX_KEY="$SRC/extensions/.local-crx.pem"
  python3 "$SRC/scripts/pack-crx3.py" \
    --dir "$SRC/extensions/.output/chrome-mv3" \
    --key "$CRX_KEY" \
    --out "$PKG_ROOT/usr/lib/lockin/extensions/lockin-chromium.crx" \
    --id-out "$PKG_ROOT/usr/lib/lockin/extensions/lockin-chromium.id" \
    --version-out "$PKG_ROOT/usr/lib/lockin/extensions/lockin-chromium.version"
  CHR_ID="$(tr -d '[:space:]' < "$PKG_ROOT/usr/lib/lockin/extensions/lockin-chromium.id")"
  if [[ -n "$CHR_ID" ]]; then
    sed -i "s|lockinv2extensionplaceholderid00|${CHR_ID}|g" "$RENDERED_CHR"
  fi
fi

# Systemd units (usrmerge canonical path on Debian 12+ and Ubuntu 22.04+)
install -Dm755 "$PACKAGING_DIR/systemd/lockind-stop-post.sh" \
  "$PKG_ROOT/usr/lib/lockin/lockind-stop-post.sh"
install -Dm644 "$PACKAGING_DIR/systemd/lockind.service" \
  "$PKG_ROOT/usr/lib/systemd/system/lockind.service"
install -Dm644 "$PACKAGING_DIR/systemd/lockind-watchdog.service" \
  "$PKG_ROOT/usr/lib/systemd/system/lockind-watchdog.service"
install -Dm644 "$PACKAGING_DIR/systemd/lockind-watchdog.timer" \
  "$PKG_ROOT/usr/lib/systemd/system/lockind-watchdog.timer"

# Native messaging manifests
MOZ_MANIFEST="$PACKAGING_DIR/native-messaging/dev.lockin.v2.native_host.mozilla.json"
install -Dm644 "$MOZ_MANIFEST" \
  "$PKG_ROOT/usr/lib/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$MOZ_MANIFEST" \
  "$PKG_ROOT/usr/lib/librewolf/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "$PKG_ROOT/etc/chromium/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "$PKG_ROOT/etc/opt/chrome/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "$PKG_ROOT/etc/brave/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "$PKG_ROOT/etc/vivaldi/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "$PKG_ROOT/etc/opt/edge/native-messaging-hosts/dev.lockin.v2.native_host.json"

install -Dm644 "$PACKAGING_DIR/dev.lockin.v2.authenticate.policy" \
  "$PKG_ROOT/usr/share/polkit-1/actions/dev.lockin.v2.authenticate.policy"
install -Dm644 "$PACKAGING_DIR/geoclue-lockin.conf" \
  "$PKG_ROOT/etc/geoclue/conf.d/lockin.conf"
install -Dm644 "$PACKAGING_DIR/dev.lockin.lockin.desktop" \
  "$PKG_ROOT/usr/share/applications/dev.lockin.lockin.desktop"
install -Dm644 "$PACKAGING_DIR/lockin.svg" \
  "$PKG_ROOT/usr/share/icons/hicolor/scalable/apps/lockin.svg"

# Persistent state directory (RuntimeDirectory=lockin and preinst/postinst manage /run/lockin)
install -dm755 "$PKG_ROOT/var/lib/lockin"
install -dm700 "$PKG_ROOT/var/lib/lockin/updates"

# Control metadata & maintainer scripts
sed \
  -e "s|@VERSION@|${VERSION}|g" \
  -e "s|@RELEASE@|${RELEASE}|g" \
  -e "s|@ARCH@|${ARCH}|g" \
  "$SCRIPT_DIR/control" > "$PKG_ROOT/DEBIAN/control"
chmod 0644 "$PKG_ROOT/DEBIAN/control"
install -Dm644 "$SCRIPT_DIR/conffiles" "$PKG_ROOT/DEBIAN/conffiles"
for script in preinst postinst prerm postrm; do
  install -Dm755 "$SCRIPT_DIR/$script" "$PKG_ROOT/DEBIAN/$script"
done

# Installed-Size in KiB (recommended by Debian Policy)
INSTALLED_KB="$(du -sk "$PKG_ROOT" --exclude="$PKG_ROOT/DEBIAN" | awk '{print $1}')"
printf 'Installed-Size: %s\n' "$INSTALLED_KB" >> "$PKG_ROOT/DEBIAN/control"

mkdir -p "$OUT_DIR"
OUT_DEB="$OUT_DIR/lockin-v2_${VERSION}-${RELEASE}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$PKG_ROOT" "$OUT_DEB"
echo "Built $OUT_DEB"
