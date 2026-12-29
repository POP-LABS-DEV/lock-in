#!/usr/bin/env bash
# Root helper invoked by lockind via systemd-run --unit=lockin-self-update to install
# a cryptographically verified Lock-In Linux package (.pkg.tar.zst, .deb, or .rpm)
# without the package manager being killed when post-upgrade restarts lockind.service.
set -euo pipefail

STAGED_DIR="/var/lib/lockin/updates"
RESULT_FILE="/run/lockin/update-result.json"

pkg="${1:-}"
if [[ -z "$pkg" ]]; then
  echo "lockin-apply-update: missing staged package path" >&2
  exit 1
fi

real_pkg="$(realpath -e "$pkg")"
if [[ "$(dirname "$real_pkg")" != "$STAGED_DIR" ]]; then
  echo "lockin-apply-update: refusing package outside $STAGED_DIR: $real_pkg" >&2
  exit 1
fi
case "$real_pkg" in
  "$STAGED_DIR"/*.pkg.tar.zst)
    backend="pacman"
    ;;
  "$STAGED_DIR"/*.deb)
    backend="apt"
    ;;
  "$STAGED_DIR"/*.rpm)
    backend="dnf"
    ;;
  *)
    echo "lockin-apply-update: refusing unsupported or unstaged package path: $real_pkg" >&2
    exit 1
    ;;
esac

write_result() {
  local status="$1"
  local message="$2"
  mkdir -p /run/lockin
  printf '{"status":"%s","message":"%s","atUnixMs":%s}\n' \
    "$status" "$message" "$(date +%s%3N)" > "$RESULT_FILE"
}

cleanup() {
  rm -f "$real_pkg"
}
trap cleanup EXIT

case "$backend" in
  pacman)
    write_result "installing" "Installing verified Arch package"
    if pacman -U --noconfirm "$real_pkg"; then
      write_result "installed" "Lock-In update installed"
    else
      write_result "failed" "pacman upgrade failed"
      exit 1
    fi
    ;;
  apt)
    write_result "installing" "Installing verified Debian/Ubuntu package"
    if DEBIAN_FRONTEND=noninteractive apt-get install -y "$real_pkg"; then
      write_result "installed" "Lock-In update installed"
    else
      write_result "failed" "apt-get upgrade failed"
      exit 1
    fi
    ;;
  dnf)
    write_result "installing" "Installing verified Fedora RPM package"
    if dnf install -y "$real_pkg"; then
      write_result "installed" "Lock-In update installed"
    else
      write_result "failed" "dnf upgrade failed"
      exit 1
    fi
    ;;
esac
