#!/usr/bin/env bash
# Build a Fedora RPM package for Lock-In v2 using rpmbuild.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PACKAGING_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SRC="$(cd "$PACKAGING_DIR/../../.." && pwd)"
OUT_DIR=""
VERSION=""
RELEASE="1"
SKIP_BUILD=0

usage() {
  cat <<'EOF'
Usage: build-rpm.sh [options]

Options:
  --src DIR        Repository root (default: auto-detected)
  --out-dir DIR    Output directory for .rpm (default: <src>/dist/linux)
  --version VER    Package version (default: from scripts/release-version.py or PKGBUILD)
  --release REL    RPM release number (default: 1)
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
    --skip-build) SKIP_BUILD=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "build-rpm.sh: unknown option: $1" >&2; usage >&2; exit 2 ;;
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
  echo "build-rpm.sh: could not determine package version" >&2
  exit 1
fi

if ! command -v rpmbuild >/dev/null 2>&1; then
  echo "build-rpm.sh: rpmbuild not found (install rpm-build)" >&2
  exit 1
fi

TOPDIR="$(mktemp -d)"
trap 'rm -rf "$TOPDIR"' EXIT
mkdir -p "$TOPDIR"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
cp "$SCRIPT_DIR/lockin-v2.spec" "$TOPDIR/SPECS/lockin-v2.spec"

rpmbuild -bb \
  --define "_topdir $TOPDIR" \
  --define "lockin_src $SRC" \
  --define "lockin_version $VERSION" \
  --define "lockin_release $RELEASE" \
  --define "lockin_skip_build $SKIP_BUILD" \
  "$TOPDIR/SPECS/lockin-v2.spec"

mkdir -p "$OUT_DIR"
cp "$TOPDIR"/RPMS/x86_64/lockin-v2-*.rpm "$OUT_DIR/"
echo "Built RPM(s) in $OUT_DIR:"
ls -la "$OUT_DIR"/lockin-v2-*.rpm
