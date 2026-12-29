#!/usr/bin/env bash
# Walk Device Owner setup for the v2 phone app, dev.lockin.v2.
#
# Device Owner can only be set on a phone with no accounts on it, and taking it
# off again needs a factory reset. This script checks both before it changes
# anything. It runs adb from the computer; the phone never runs adb itself.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PACKAGE=dev.lockin.v2
ADMIN="${PACKAGE}/${PACKAGE}.LockInDeviceAdminReceiver"
ADB_SERIAL="${ADB_SERIAL:-}"
DRY=0

if [[ -t 1 && -z "${NO_COLOR:-}" ]]; then
  C_OK=$'\033[32m'
  C_WARN=$'\033[33m'
  C_FAIL=$'\033[31m'
  C_DIM=$'\033[2m'
  C_OFF=$'\033[0m'
else
  C_OK=""
  C_WARN=""
  C_FAIL=""
  C_DIM=""
  C_OFF=""
fi

usage() {
  cat <<'EOF'
usage: scripts/device-owner.sh [--dry-run] [--serial SERIAL]

Sets dev.lockin.v2 as Device Owner over adb. It checks that a phone is
attached and that no accounts are left on it, prints what it will do, and
waits for a typed confirmation before it runs the command.

  --dry-run    Print every step and change nothing. Safe with no device.
  --serial     adb serial. Defaults to ADB_SERIAL, else the one device.

Taking Device Owner off again needs a factory reset. That erases the phone.
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run) DRY=1 ;;
    --serial)
      ADB_SERIAL="${2:-}"
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      echo "${C_FAIL}unknown option: $1${C_OFF}" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

adb_cmd() {
  if [[ -n "$ADB_SERIAL" ]]; then
    adb -s "$ADB_SERIAL" "$@"
  else
    adb "$@"
  fi
}

note() { printf '%s\n' "${C_DIM}$*${C_OFF}"; }
good() { printf '%s%s%s\n' "$C_OK" "$*" "$C_OFF"; }
warn() { printf '%s%s%s\n' "$C_WARN" "$*" "$C_OFF"; }
fail() { printf '%s%s%s\n' "$C_FAIL" "$*" "$C_OFF" >&2; }

step() { printf '\n==> %s\n' "$1"; }

# ---------------------------------------------------------------- checks

step "Checking adb"
if ! command -v adb >/dev/null 2>&1; then
  fail "adb is not on PATH. Install the Android platform-tools."
  exit 1
fi

devices="$(adb devices | tail -n +2 | grep -v '^[[:space:]]*$' || true)"
if [[ -z "$devices" ]]; then
  fail "No phone is attached. Plug it in, allow USB debugging, and try again."
  exit 1
fi
if [[ $(printf '%s\n' "$devices" | wc -l) -gt 1 && -z "$ADB_SERIAL" ]]; then
  fail "More than one device is attached. Pass --serial."
  printf '%s\n' "$devices" >&2
  exit 1
fi
unauthorized="$(printf '%s\n' "$devices" | grep -c 'unauthorized' || true)"
if [[ "$unauthorized" != "0" ]]; then
  fail "The phone has not allowed this computer. Accept the RSA prompt, then try again."
  exit 1
fi
good "One device attached."
printf '%s\n' "$devices" | sed 's/^/    /'

step "Checking for accounts"
# Android refuses set-device-owner while any account is on the phone.
accounts="$(adb_cmd shell dumpsys account 2>/dev/null \
  | sed -n 's/^[[:space:]]*Account {name=\([^,]*\), type=\([^}]*\)}.*/\1 (\2)/p' \
  | sort -u || true)"
if [[ -n "$accounts" ]]; then
  fail "Accounts are still on the phone. Device Owner cannot be set while any account exists."
  printf '%s\n' "$accounts" | sed 's/^/    remove: /'
  note "Settings > Passwords and accounts, remove every account, then run this again."
  exit 1
fi
good "No accounts on the phone."

step "Checking that Lock-In is not already device owner"
owner="$(adb_cmd shell dpm list-owners 2>/dev/null || true)"
if printf '%s' "$owner" | grep -q "$PACKAGE"; then
  good "Already device owner."
  printf '%s\n' "$owner" | sed 's/^/    /'
  exit 0
fi
note "Current owners: ${owner:-none}"

# ---------------------------------------------------------------- plan

step "What Device Owner adds"
cat <<'EOF'
    Lock-In cannot be uninstalled, force stopped, or have its data cleared.
    System settings, safe mode, and a factory reset can be blocked.
    New installs can be frozen. USB debugging and file transfer can be blocked.
    Extra users, private space, and cloud backup of app data can be blocked.

  Without it, rules still run. Those lines stay off on Device Protection.
EOF

step "What it cannot undo"
cat <<'EOF'
    Taking Device Owner off again needs a factory reset. That erases the
    phone: every app, photo, and account on it. There is no other way back.
EOF

step "What it needs first"
cat <<'EOF'
    No Google account and no other account may be on the phone while this
    runs. Add them back after Device Owner is set.

    The phone has to be at a fresh state. If Lock-In has data on it, clear
    its data first, or the command is refused.
EOF

step "Command"
cat <<EOF
    adb shell dpm set-device-owner $ADMIN
EOF

if [[ "$DRY" == 1 ]]; then
  warn "Dry run. Nothing was changed."
  exit 0
fi

step "Confirm"
printf 'Type %s to run it, anything else to stop: ' "SET-DEVICE-OWNER"
read -r answer
if [[ "$answer" != "SET-DEVICE-OWNER" ]]; then
  note "Stopped. Nothing was changed."
  exit 0
fi

step "Setting device owner"
if ! adb_cmd shell dpm set-device-owner "$ADMIN"; then
  fail "The command was refused. Check the accounts and the fresh state above."
  exit 1
fi

step "Checking the result"
owner="$(adb_cmd shell dpm list-owners 2>/dev/null || true)"
if printf '%s' "$owner" | grep -q "$PACKAGE"; then
  good "Device Owner is set."
  printf '%s\n' "$owner" | sed 's/^/    /'
  note "Open Lock-In > Device protection. Every line under What it guards should read On."
  exit 0
fi
fail "The command ran but Lock-In is not the owner."
printf '%s\n' "$owner" | sed 's/^/    /'
exit 1
