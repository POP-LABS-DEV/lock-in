#!/usr/bin/env bash
# Boots one headless emulator. The golden container creates the AVD.
# Shard copies already contain the snapshot under the mounted AVD dir.
set -euo pipefail

log() { printf 'lockin-harness: %s\n' "$*" >&2; }

AVD_NAME="${LOCKIN_HARNESS_AVD_NAME:-lockin}"
PKG="${LOCKIN_HARNESS_IMAGE_PKG:?system image package is unset}"
GOLDEN="${GOLDEN:-0}"
READ_ONLY="${READ_ONLY:-0}"
SNAPSHOT="${SNAPSHOT:-}"
CORES="${LOCKIN_HARNESS_CORES:-2}"
MEM="${LOCKIN_HARNESS_MEM_MB:-3072}"

export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-/opt/android-sdk}"
export ANDROID_HOME="$ANDROID_SDK_ROOT"
export ANDROID_AVD_HOME="${ANDROID_AVD_HOME:-/avd}"
export ANDROID_USER_HOME="${ANDROID_USER_HOME:-/root/.android}"
export ANDROID_EMU_ENABLE_CRASH_REPORT=0
export HOME=/root
export QT_QPA_PLATFORM=offscreen
export QEMU_AUDIO_DRV=none

if [[ ! -e /dev/kvm ]]; then
  log "/dev/kvm is missing; refusing to boot without KVM"
  exit 1
fi
if ! emulator -accel-check; then
  log "emulator -accel-check failed"
  exit 1
fi

mkdir -p "$ANDROID_USER_HOME"
if [[ -f /keys/adbkey.pub ]]; then
  cp /keys/adbkey.pub "$ANDROID_USER_HOME/adbkey.pub"
  chmod 644 "$ANDROID_USER_HOME/adbkey.pub"
fi

cfg="$ANDROID_AVD_HOME/$AVD_NAME.avd/config.ini"
if [[ ! -f "$cfg" ]]; then
  if [[ "$GOLDEN" != 1 ]]; then
    log "AVD is missing. Start the writable golden with: ctl.sh up --golden"
    exit 1
  fi
  if [[ ! -w "$ANDROID_AVD_HOME" ]]; then
    log "golden AVD directory is not writable"
    exit 1
  fi
  log "creating AVD $AVD_NAME from $PKG"
  create_avd() {
    set +o pipefail
    echo no | avdmanager create avd "$@" --force
    local rc=${PIPESTATUS[1]}
    set -o pipefail
    return "$rc"
  }
  create_avd -n "$AVD_NAME" -k "$PKG" -d pixel_6 || true
  if [[ ! -f "$cfg" ]]; then
    create_avd -n "$AVD_NAME" -k "$PKG" || true
  fi
  if [[ ! -f "$cfg" ]]; then
    log "avdmanager did not write $cfg"
    exit 1
  fi
fi

if [[ "$GOLDEN" == 1 ]]; then
  find "$ANDROID_AVD_HOME" -name '*.lock' -delete 2>/dev/null || true
  # Command line -memory/-cores override these; the file is what the snapshot stores.
  set_cfg() {
    local key="$1" val="$2"
    if grep -q "^${key}=" "$cfg"; then
      sed -i "s|^${key}=.*|${key}=${val}|" "$cfg"
    else
      printf '%s=%s\n' "$key" "$val" >> "$cfg"
    fi
  }
  set_cfg hw.keyboard yes
  set_cfg hw.ramSize "$MEM"
  set_cfg hw.cpu.ncore "$CORES"
  set_cfg hw.gpu.enabled yes
  set_cfg hw.gpu.mode swiftshader_indirect
  set_cfg PlayStore.enabled false
  set_cfg disk.dataPartition.size 2048M
  set_cfg showDeviceFrame no
fi

if [[ -n "$SNAPSHOT" && ! -d "$ANDROID_AVD_HOME/$AVD_NAME.avd/snapshots/$SNAPSHOT" ]]; then
  log "snapshot $SNAPSHOT is not in the AVD"
  exit 1
fi

SHARD="${SHARD:-0}"
CONSOLE_PORT=$((5554 + 2 * SHARD))
ADB_PORT=$((CONSOLE_PORT + 1))
PROXY_PORT="${LOCKIN_HARNESS_PROXY_PORT:-$((25000 + SHARD))}"
if [[ "$PROXY_PORT" == "$CONSOLE_PORT" || "$PROXY_PORT" == "$ADB_PORT" ]]; then
  log "proxy port $PROXY_PORT collides with emulator $CONSOLE_PORT/$ADB_PORT"
  exit 1
fi

args=(
  -avd "$AVD_NAME"
  -port "$CONSOLE_PORT"
  -no-window
  -no-audio
  -no-boot-anim
  -gpu swiftshader_indirect
  -accel on
  -cores "$CORES"
  -memory "$MEM"
  -no-metrics
  -skin 1080x1920
  -camera-back none
  -camera-front none
  -netdelay none
  -netspeed full
)

# Host adb connects over the published port. Without this, the guest stays
# offline waiting for a key the container never prompts for.
if emulator -help 2>/dev/null | grep -q -- '-skip-adb-auth'; then
  args+=(-skip-adb-auth)
fi

if [[ "$READ_ONLY" == 1 ]]; then
  args+=(-read-only)
fi
if [[ "$GOLDEN" != 1 ]]; then
  args+=(-no-snapshot-save)
fi

if [[ -n "$SNAPSHOT" ]]; then
  args+=(-snapshot "$SNAPSHOT")
else
  args+=(-no-snapshot-load)
fi
if [[ "${WIPE_DATA:-0}" == 1 ]]; then
  if [[ "$GOLDEN" != 1 ]]; then
    log "wipe-data is only valid for the golden emulator"
    exit 1
  fi
  # A raced install leaves Package Manager mid-session. Provision boots clean.
  args+=(-wipe-data)
fi

# Emulator adb binds 127.0.0.1 only. The published host port lands on PROXY_PORT.
setsid socat TCP-LISTEN:"$PROXY_PORT",fork,reuseaddr,bind=0.0.0.0 TCP:127.0.0.1:"$ADB_PORT" >/tmp/socat.log 2>&1 &

log "api=${LOCKIN_HARNESS_API:-unset} snapshot=${SNAPSHOT:-<none>} cores=$CORES memory=$MEM console=$CONSOLE_PORT adb=127.0.0.1:$ADB_PORT proxy=$PROXY_PORT"
# /dev/null, not a pipe. A closed pipe makes this emulator quit.
exec emulator "${args[@]}" </dev/null
