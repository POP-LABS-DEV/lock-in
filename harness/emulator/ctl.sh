#!/usr/bin/env bash
# Lock-In v2 emulator lifecycle.
#
# Adb is published on 127.0.0.1 only. Shard n uses 127.0.0.1:$((15555 + 2*n)).
# The golden volume lockin-harness-avd is writable only for `up --golden` on shard 0.
# Other shards copy that volume into lockin-harness-avd-<n> (recreated on every up)
# and boot with -snapshot. The copy is discarded on down. A shard will not start
# while the golden emulator is running. Boots take the ctl lock for the whole
# wait, so two emulators never boot at once.
set -euo pipefail

ORIG_ARGS=("$@")
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IMAGE="${LOCKIN_HARNESS_IMAGE:-lockin-harness-emu:local}"
GOLDEN_VOLUME=lockin-harness-avd
AVD_NAME=lockin
KEYDIR="$ROOT/.keys"
KEYFILE="$KEYDIR/adbkey"
# Same path as crates/lockin-harness HarnessLock. The runner holds it and sets
# LOCKIN_HARNESS_LOCK_HELD=1 so nested ctl.sh does not flock again and deadlock.
LOCK_FILE="${XDG_RUNTIME_DIR:-/tmp}/lockin-harness.lock"

# ANDROID_SERIAL would point adb at the Pixel if a command ever omitted -s.
unset ANDROID_SERIAL
# Private server so a connect/disconnect cannot touch any other adb device.
export ANDROID_ADB_SERVER_PORT="${ANDROID_ADB_SERVER_PORT:-15037}"

log() { printf 'lockin-harness: %s\n' "$*" >&2; }

usage() {
  cat <<'EOF'
usage: ctl.sh [--shard n] [--golden] [--snapshot name] <command>

  build
  up [--golden] [--wipe-data] [--snapshot name]
  down
  serial
  status
  wait-boot
  up-many N [--snapshot name]
  down-all
  snapshot-save NAME
  snapshot-load NAME
  console <command...>
  shell [args...]
  adb [args...]

Shard defaults to SHARD or 0. Shard n publishes adb on 127.0.0.1:$((15555+2*n)).
`up --golden` (or SHARD=0 GOLDEN=1) is the writable provisioner. `--wipe-data`
is only valid with `--golden`: it drops userdata and snapshots so device-owner
setup starts from an empty image. Other boots copy
the golden AVD and load SNAPSHOT (default provisioned). `wait-boot` blocks until
sys.boot_completed on an already-started shard. `status` lists harness containers.
Cores and RAM: LOCKIN_HARNESS_CORES (2), LOCKIN_HARNESS_MEM_MB (3072).
EOF
}

serial_for() {
  local shard="$1"
  printf '127.0.0.1:%s\n' "$((15555 + 2 * shard))"
}

require_shard() {
  [[ "${SHARD:-}" =~ ^[0-9]+$ ]] || { log "shard must be an integer"; exit 1; }
  local max="${LOCKIN_HARNESS_MAX_SHARDS:-4}"
  [[ "$max" =~ ^[0-9]+$ ]] || { log "LOCKIN_HARNESS_MAX_SHARDS must be an integer"; exit 1; }
  if (( SHARD >= max )); then
    log "shard $SHARD is outside 0..$((max - 1)) (LOCKIN_HARNESS_MAX_SHARDS=$max)"
    exit 1
  fi
}

assert_loopback() {
  local serial="$1" shard="$2" want
  want="$(serial_for "$shard")"
  if [[ "$serial" != "$want" || ! "$serial" =~ ^127\.0\.0\.1:[0-9]+$ ]]; then
    log "refusing adb serial ${serial}"
    exit 1
  fi
}

require_snap_name() {
  [[ "${1:-}" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || {
    log "snapshot name must match [A-Za-z0-9][A-Za-z0-9._-]*"
    exit 1
  }
}

require_resources() {
  [[ "${LOCKIN_HARNESS_CORES:-2}" =~ ^[1-9][0-9]*$ ]] || { log "bad LOCKIN_HARNESS_CORES"; exit 1; }
  [[ "${LOCKIN_HARNESS_MEM_MB:-3072}" =~ ^[1-9][0-9]*$ ]] || { log "bad LOCKIN_HARNESS_MEM_MB"; exit 1; }
}

pick_engine() {
  if [[ -n "${ENGINE:-}" ]]; then
    return 0
  fi
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    ENGINE=docker
  elif command -v podman >/dev/null 2>&1 && podman info >/dev/null 2>&1; then
    ENGINE=podman
  else
    log "docker and podman are unavailable"
    exit 1
  fi
}

ensure_image() {
  if "$ENGINE" image inspect "$IMAGE" >/dev/null 2>&1; then
    return 0
  fi
  log "building $IMAGE"
  "$ENGINE" build -t "$IMAGE" "$ROOT"
}

ensure_adb() {
  if [[ -n "${ADB:-}" ]]; then
    return 0
  fi
  if [[ -n "${LOCKIN_HARNESS_ADB:-}" && -x "$LOCKIN_HARNESS_ADB" ]]; then
    ADB="$LOCKIN_HARNESS_ADB"
  elif command -v adb >/dev/null 2>&1; then
    ADB="$(command -v adb)"
  elif [[ -x "$HOME/Android/Sdk/platform-tools/adb" ]]; then
    ADB="$HOME/Android/Sdk/platform-tools/adb"
  else
    log "adb not found on the host"
    return 1
  fi
}

ensure_keys() {
  ensure_adb
  if [[ -f "$KEYFILE" && -f "$KEYFILE.pub" ]]; then
    return 0
  fi
  mkdir -p "$KEYDIR"
  chmod 700 "$KEYDIR"
  "$ADB" keygen "$KEYFILE"
  chmod 600 "$KEYFILE"
  chmod 644 "$KEYFILE.pub"
}

container_name() { printf 'lockin-harness-emu-%s\n' "$1"; }

inspect_label() {
  local name="$1" key="$2" val
  val="$("$ENGINE" inspect -f "{{index .Config.Labels \"$key\"}}" "$name" 2>/dev/null || true)"
  [[ "$val" == "<no value>" ]] && val=""
  printf '%s\n' "$val"
}

is_running() {
  local name="$1" state
  state="$("$ENGINE" inspect -f '{{.State.Running}}' "$name" 2>/dev/null || true)"
  [[ "$state" == true ]]
}

golden_running() {
  local ids
  ids="$("$ENGINE" ps -q --filter label=lockin.harness.mode=golden)"
  [[ -n "$ids" ]]
}

any_running() {
  local ids
  ids="$("$ENGINE" ps -q --filter label=lockin.harness.shard)"
  [[ -n "$ids" ]]
}

adb_connect() {
  local serial="$1" timeout="${2:-45}" deadline state=""
  assert_loopback "$serial" "$SHARD"
  ADB_VENDOR_KEYS="$KEYFILE" "$ADB" start-server >/dev/null 2>&1 || true
  deadline=$((SECONDS + timeout))
  while (( SECONDS < deadline )); do
    ADB_VENDOR_KEYS="$KEYFILE" "$ADB" disconnect "$serial" >/dev/null 2>&1 || true
    ADB_VENDOR_KEYS="$KEYFILE" "$ADB" connect "$serial" >/dev/null 2>&1 || true
    state="$(ADB_VENDOR_KEYS="$KEYFILE" "$ADB" -s "$serial" get-state 2>/dev/null | tr -d '\r' || true)"
    if [[ "$state" == device ]]; then
      return 0
    fi
    sleep 1
  done
  log "adb $serial stayed ${state:-down} after ${timeout}s"
  return 1
}

adb_disconnect() {
  local serial="$1"
  assert_loopback "$serial" "$SHARD"
  ADB_VENDOR_KEYS="$KEYFILE" "$ADB" disconnect "$serial" >/dev/null 2>&1 || true
}

adb_shell() {
  local serial="$1"
  shift
  adb_connect "$serial" "${ADB_CONNECT_TIMEOUT:-45}" || return 1
  ADB_VENDOR_KEYS="$KEYFILE" "$ADB" -s "$serial" shell "$@"
}

# Banner, then `auth <token>`, then exactly one command, then quit.
# Each line is its own write. The greeting OK is not an auth result.
emu_console() {
  local name="$1"
  shift
  local cmd="$*"
  "$ENGINE" exec -i -e "EMU_CMD=$cmd" "$name" /bin/bash -s <<'EOF'
set -u
port=$((5554 + 2 * ${SHARD:-0}))
token="$(tr -d '\r\n' < /root/.emulator_console_auth_token 2>/dev/null || true)"
exec 3<>/dev/tcp/127.0.0.1/"$port" || { echo "KO: cannot connect to emulator console on $port"; exit 0; }
read_reply() {
  local deadline=$((SECONDS + 180)) line
  while (( SECONDS < deadline )); do
    if IFS= read -r -t 5 line <&3; then
      line="${line%$'\r'}"
      printf '%s\n' "$line"
      case "$line" in
        OK*|KO*) return 0 ;;
      esac
    fi
  done
  echo "KO: console timed out"
  return 0
}
echo "--- banner ---"
read_reply
printf 'auth %s\n' "$token" >&3
echo "--- auth ---"
read_reply
printf '%s\n' "$EMU_CMD" >&3
echo "--- command ---"
read_reply
printf 'quit\n' >&3 || true
EOF
}

logs_suggest_fatal() {
  local name="$1"
  "$ENGINE" logs --tail 60 "$name" 2>&1 | grep -E \
    'Read-only file system|requires hardware acceleration|AVD .* already running|invalid command-line parameter|Unknown option|PANIC:|snapshot operation for .* is pending' \
    >/dev/null
}

dump_fail() {
  local name="$1"
  log "last logs from $name"
  "$ENGINE" logs --tail 80 "$name" >&2 || true
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
}

wait_boot() {
  local serial="$1" name="$2" timeout="$3"
  local deadline=$((SECONDS + timeout)) saw=0 got
  while (( SECONDS < deadline )); do
    if ! is_running "$name"; then
      log "container $name exited before boot completed"
      return 1
    fi
    if logs_suggest_fatal "$name"; then
      log "emulator reported a fatal error"
      return 1
    fi
    got="$(ADB_CONNECT_TIMEOUT=2 adb_shell "$serial" getprop sys.boot_completed 2>/dev/null | tr -d '\r' || true)"
    if [[ "$got" == 1 ]]; then
      saw=$((saw + 1))
      if (( saw >= 2 )); then
        return 0
      fi
    else
      saw=0
    fi
    sleep 2
  done
  log "timed out after ${timeout}s waiting for $serial"
  return 1
}

golden_prep() {
  local serial="$1" attempt
  for attempt in 1 2 3 4 5; do
    if adb_shell "$serial" settings put global device_provisioned 1 \
      && adb_shell "$serial" settings put secure user_setup_complete 1 \
      && adb_shell "$serial" settings put global stay_on_while_plugged_in 3; then
      return 0
    fi
    sleep 2
  done
  log "could not mark the device provisioned; the snapshot may stop on the setup wizard"
}

print_serial() {
  [[ "${LOCKIN_HARNESS_QUIET_SERIAL:-}" == 1 ]] && return 0
  serial_for "$1"
}

golden_has_snapshot() {
  local snap="$1"
  "$ENGINE" volume inspect "$GOLDEN_VOLUME" >/dev/null 2>&1 || return 1
  "$ENGINE" run --rm --entrypoint /usr/bin/test \
    -v "$GOLDEN_VOLUME":/avd:ro \
    "$IMAGE" -d "/avd/$AVD_NAME.avd/snapshots/$snap"
}

run_container() {
  local shard="$1" mode="$2" snap="$3" avd_kind="$4"
  local name serial port cores mem golden=0 published proxy
  name="$(container_name "$shard")"
  serial="$(serial_for "$shard")"
  port="${serial##*:}"
  proxy=$((25000 + shard))
  cores="${LOCKIN_HARNESS_CORES:-2}"
  mem="${LOCKIN_HARNESS_MEM_MB:-3072}"
  local -a vol=()
  if [[ "$mode" == golden ]]; then
    golden=1
    vol+=(-v "$GOLDEN_VOLUME:/avd")
  else
    vol+=(-v "lockin-harness-avd-$shard:/avd")
  fi

  local attempt
  for attempt in 1 2; do
    "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
    "$ENGINE" run -d \
      --name "$name" \
      --init \
      --label "lockin.harness.shard=$shard" \
      --label "lockin.harness.mode=$mode" \
      --label "lockin.harness.avd=$avd_kind" \
      --device /dev/kvm \
      --shm-size=4g \
      --security-opt seccomp=unconfined \
      -p "127.0.0.1:${port}:${proxy}" \
      -v "$KEYFILE.pub:/keys/adbkey.pub:ro" \
      "${vol[@]}" \
      -e "GOLDEN=$golden" \
      -e "WIPE_DATA=${WIPE_DATA:-0}" \
      -e "SHARD=$shard" \
      -e "LOCKIN_HARNESS_PROXY_PORT=$proxy" \
      -e "SNAPSHOT=$snap" \
      -e "LOCKIN_HARNESS_CORES=$cores" \
      -e "LOCKIN_HARNESS_MEM_MB=$mem" \
      "$IMAGE" >/dev/null
    published="$("$ENGINE" port "$name" "${proxy}/tcp" 2>/dev/null | tr -d '\r' || true)"
    if [[ "$published" == "127.0.0.1:$port" ]]; then
      return 0
    fi
    log "adb publish attempt $attempt was '${published:-<none>}'"
    "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
    sleep 1
  done
  log "refusing adb publish '${published:-<none>}' (want 127.0.0.1:$port)"
  return 1
}

copy_avd() {
  local shard="$1" snap="$2" vol="lockin-harness-avd-$shard"
  log "recreating $vol from $GOLDEN_VOLUME"
  "$ENGINE" volume rm -f "$vol" >/dev/null 2>&1 || true
  "$ENGINE" volume create "$vol" >/dev/null
  "$ENGINE" run --rm \
    --entrypoint /bin/bash \
    -e "SNAPSHOT=$snap" \
    -v "$GOLDEN_VOLUME":/golden:ro \
    -v "$vol":/avd \
    "$IMAGE" \
    -c 'shopt -s dotglob nullglob; rm -rf /avd/*; if cp -a --reflink=always /golden/. /avd/; then echo "lockin-harness: AVD copy used reflink (copy-on-write)" >&2; else echo "lockin-harness: reflink unavailable, full copy" >&2; rm -rf /avd/*; cp -a /golden/. /avd/; fi; test -d "/avd/lockin.avd/snapshots/$SNAPSHOT"'
}

remove_copy_volume() {
  local shard="$1"
  "$ENGINE" volume rm "lockin-harness-avd-$shard" >/dev/null 2>&1 || true
}

# A killed emulator leaves hardware-qemu.ini.lock behind. On a read-only mount
# the next snapshot load waits on that lock and then exits.
clear_golden_locks() {
  "$ENGINE" run --rm --entrypoint /bin/bash \
    -v "$GOLDEN_VOLUME":/avd \
    "$IMAGE" \
    -c 'find /avd -name "*.lock" -delete; find /avd -name "*.lk" -delete'
}

boot_timeout_for() {
  local mode="$1"
  if [[ "$mode" == golden ]]; then
    printf '%s\n' "${LOCKIN_HARNESS_BOOT_TIMEOUT:-360}"
  else
    printf '%s\n' "${LOCKIN_HARNESS_SNAPSHOT_BOOT_TIMEOUT:-420}"
  fi
}

# flock -o closes the lock fd before exec, so adb and conmon cannot inherit it.
# An inherited fd keeps the lock after this script exits and the next boot waits forever.
lock_ctl() {
  if [[ "${LOCKIN_HARNESS_LOCK_HELD:-}" == 1 ]]; then
    return 0
  fi
  mkdir -p "$(dirname "$LOCK_FILE")" 2>/dev/null || true
  if ! flock -n -x "$LOCK_FILE" -c true 2>/dev/null; then
    log "waiting up to 600s for another harness operation to finish"
  fi
  export LOCKIN_HARNESS_LOCK_HELD=1
  if ! flock -w 600 -o -x "$LOCK_FILE" "$0" "${ORIG_ARGS[@]}"; then
    local rc=$?
    if ! flock -n -x "$LOCK_FILE" -c true 2>/dev/null; then
      log "timed out after 600s waiting for the harness lock"
      exit 1
    fi
    exit "$rc"
  fi
  exit 0
}

cmd_up() {
  lock_ctl
  require_shard
  require_resources
  pick_engine
  ensure_image
  ensure_adb
  ensure_keys

  local shard="$SHARD" golden=0 name serial mode timeout snap
  [[ "${GOLDEN:-0}" == 1 ]] && golden=1
  if [[ "$golden" == 1 && "$shard" != 0 ]]; then
    log "--golden is only valid for shard 0"
    exit 1
  fi
  name="$(container_name "$shard")"
  serial="$(serial_for "$shard")"
  if [[ "${WIPE_DATA:-0}" == 1 && "$golden" != 1 ]]; then
    log "--wipe-data is only valid with --golden"
    exit 1
  fi

  if is_running "$name"; then
    if [[ "${WIPE_DATA:-0}" == 1 ]]; then
      log "golden emulator is already running; down it before --wipe-data"
      exit 1
    fi
    mode="$(inspect_label "$name" lockin.harness.mode)"
    if [[ "$golden" == 1 && "$mode" != golden ]]; then
      log "shard 0 is already a copy; down it before --golden"
      exit 1
    fi
    if [[ "$golden" == 0 && "$mode" == golden ]]; then
      log "golden writable emulator is running; refusing shard $shard"
      exit 1
    fi
  timeout="$(boot_timeout_for "$mode")"
    if ! wait_boot "$serial" "$name" "$timeout"; then
      dump_fail "$name"
      exit 1
    fi
    [[ "$mode" == golden ]] && golden_prep "$serial"
    print_serial "$shard"
    return 0
  fi

  if [[ "$golden" == 1 ]]; then
    if any_running; then
      log "stop other harness emulators before a writable golden boot"
      exit 1
    fi
    snap=""
    if [[ "${WIPE_DATA:-0}" == 1 ]]; then
      log "clearing golden snapshots before wipe-data"
      "$ENGINE" run --rm --entrypoint /bin/bash \
        -v "$GOLDEN_VOLUME":/avd \
        "$IMAGE" \
        -c 'find /avd -name "*.lock" -delete; rm -rf /avd/'"$AVD_NAME"'.avd/snapshots'
    fi
  else
    if golden_running; then
      log "golden writable emulator is running; refusing shard $shard"
      exit 1
    fi
    snap="${SNAPSHOT:-provisioned}"
    require_snap_name "$snap"
    if ! golden_has_snapshot "$snap"; then
      log "golden AVD has no snapshot '$snap'"
      exit 1
    fi
    clear_golden_locks
    "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
    copy_avd "$shard" "$snap"
    if ! run_container "$shard" copy "$snap" copy; then
      exit 1
    fi
    if ! wait_boot "$serial" "$name" "$(boot_timeout_for copy)"; then
      dump_fail "$name"
      exit 1
    fi
    log "shard $shard booted from a private copy of the golden AVD (snapshot $snap)"
    print_serial "$shard"
    return 0
  fi

  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  run_container "$shard" golden "" golden
  if ! wait_boot "$serial" "$name" "$(boot_timeout_for golden)"; then
    dump_fail "$name"
    exit 1
  fi
  golden_prep "$serial"
  print_serial "$shard"
}

cmd_down() {
  lock_ctl
  require_shard
  pick_engine
  local name serial avd_mode=""
  name="$(container_name "$SHARD")"
  serial="$(serial_for "$SHARD")"
  if "$ENGINE" inspect "$name" >/dev/null 2>&1; then
    avd_mode="$(inspect_label "$name" lockin.harness.avd)"
  fi
  if ensure_adb; then
    [[ -f "$KEYFILE" ]] || ensure_keys || true
    adb_disconnect "$serial"
  fi
  # rm -f sends SIGKILL. Qemu then never flushes snapshots/<name> onto the volume.
  if [[ "$avd_mode" == golden ]] && is_running "$name"; then
    "$ENGINE" exec "$name" sync >/dev/null 2>&1 || true
    "$ENGINE" stop -t 40 "$name" >/dev/null 2>&1 || true
  fi
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  if [[ "$avd_mode" == golden ]]; then
    clear_golden_locks || true
  fi
  if [[ "$avd_mode" == copy ]]; then
    remove_copy_volume "$SHARD"
  fi
}

cmd_down_all() {
  lock_ctl
  pick_engine
  local id shard avd_mode serial
  ensure_adb || true
  while read -r id; do
    [[ -z "$id" ]] && continue
    shard="$(inspect_label "$id" lockin.harness.shard)"
    avd_mode="$(inspect_label "$id" lockin.harness.avd)"
    if [[ "$shard" =~ ^[0-9]+$ && -n "${ADB:-}" && -f "$KEYFILE" ]]; then
      serial="$(serial_for "$shard")"
      SHARD="$shard"
      adb_disconnect "$serial"
    fi
    if [[ "$avd_mode" == golden ]] && is_running "$id"; then
      "$ENGINE" exec "$id" sync >/dev/null 2>&1 || true
      "$ENGINE" stop -t 40 "$id" >/dev/null 2>&1 || true
    fi
    "$ENGINE" rm -f "$id" >/dev/null 2>&1 || true
    if [[ "$avd_mode" == copy && "$shard" =~ ^[0-9]+$ ]]; then
      remove_copy_volume "$shard"
    fi
  done < <("$ENGINE" ps -aq --filter label=lockin.harness.shard)

  local vol
  while read -r vol; do
    [[ "$vol" == lockin-harness-avd-* ]] || continue
    "$ENGINE" volume rm -f "$vol" >/dev/null 2>&1 || true
  done < <("$ENGINE" volume ls -q)
  clear_golden_locks || true
}

cmd_up_many() {
  lock_ctl
  local n="${1:-}" max start i fail=0 elapsed
  [[ "$n" =~ ^[1-9][0-9]*$ ]] || { log "usage: ctl.sh up-many N"; exit 1; }
  max="${LOCKIN_HARNESS_MAX_SHARDS:-4}"
  [[ "$max" =~ ^[0-9]+$ ]] || { log "bad LOCKIN_HARNESS_MAX_SHARDS"; exit 1; }
  if (( n > max )); then
    log "refusing up-many $n (LOCKIN_HARNESS_MAX_SHARDS=$max)"
    exit 1
  fi
  pick_engine
  ensure_image
  if golden_running; then
    log "golden writable emulator is running; refusing shard copies"
    exit 1
  fi
  start=$(date +%s)
  for ((i = 0; i < n; i++)); do
    GOLDEN=0 SHARD="$i" LOCKIN_HARNESS_QUIET_SERIAL=1 "$0" up || fail=1
    if (( fail )); then
      break
    fi
  done
  elapsed=$(( $(date +%s) - start ))
  log "up-many $n boot wall time ${elapsed}s"
  if (( fail )); then
    exit 1
  fi
  for ((i = 0; i < n; i++)); do
    serial_for "$i"
  done
}

cmd_snapshot_save() {
  lock_ctl
  local snap="${1:-}" serial name out
  require_snap_name "$snap"
  require_shard
  pick_engine
  ensure_adb
  ensure_keys
  name="$(container_name "$SHARD")"
  serial="$(serial_for "$SHARD")"
  if ! is_running "$name"; then
    log "$name is not running"
    exit 1
  fi
  if [[ "$(inspect_label "$name" lockin.harness.mode)" != golden ]]; then
    log "snapshot-save only writes the golden AVD; this shard is not golden"
    exit 1
  fi
  adb_shell "$serial" sync >/dev/null || true
  out="$(emu_console "$name" "avd snapshot save $snap" || true)"
  printf '%s\n' "$out" >&2
  if [[ "$(printf '%s\n' "$out" | grep -E '^(OK|KO)' | tail -n 1)" != OK* ]]; then
    log "snapshot save failed"
    exit 1
  fi
  local attempt
  for attempt in 1 2 3 4 5; do
    if "$ENGINE" exec "$name" /usr/bin/test -d "/avd/$AVD_NAME.avd/snapshots/$snap"; then
      # The directory shows up before qemu finishes the qcow write. sync, or a
      # later SIGKILL drops snapshots/provisioned from the volume.
      "$ENGINE" exec "$name" sync >/dev/null 2>&1 || true
      return 0
    fi
    sleep 1
  done
  log "snapshot $snap was not written under /avd/$AVD_NAME.avd/snapshots"
  "$ENGINE" exec "$name" /usr/bin/find "/avd/$AVD_NAME.avd/snapshots" -maxdepth 2 >&2 || true
  exit 1
}

cmd_snapshot_load() {
  lock_ctl
  local snap="${1:-}" serial name mode avd_kind
  require_snap_name "$snap"
  require_shard
  pick_engine
  ensure_adb
  ensure_keys
  name="$(container_name "$SHARD")"
  serial="$(serial_for "$SHARD")"
  mode=copy
  avd_kind=copy
  if "$ENGINE" inspect "$name" >/dev/null 2>&1; then
    mode="$(inspect_label "$name" lockin.harness.mode)"
    avd_kind="$(inspect_label "$name" lockin.harness.avd)"
  fi
  [[ -n "$mode" ]] || mode=copy
  [[ -n "$avd_kind" ]] || avd_kind=copy
  if [[ "$avd_kind" == copy ]] && ! "$ENGINE" volume inspect "lockin-harness-avd-$SHARD" >/dev/null 2>&1; then
    log "shard $SHARD has no AVD copy to restart onto snapshot $snap"
    exit 1
  fi
  # Console `avd snapshot load` segfaults qemu (exit 139) on this image after a
  # -snapshot boot. Restarting the same AVD with -snapshot is the load.
  adb_disconnect "$serial" || true
  "$ENGINE" rm -f "$name" >/dev/null 2>&1 || true
  if [[ "$mode" == golden ]]; then
    run_container "$SHARD" golden "$snap" golden || exit 1
  else
    run_container "$SHARD" copy "$snap" copy || exit 1
  fi
  if ! wait_boot "$serial" "$name" "$(boot_timeout_for "$mode")"; then
    dump_fail "$name"
    exit 1
  fi
}

cmd_wait_boot() {
  require_shard
  pick_engine
  ensure_adb
  ensure_keys
  local name serial mode
  name="$(container_name "$SHARD")"
  serial="$(serial_for "$SHARD")"
  if ! is_running "$name"; then
    log "$name is not running"
    exit 1
  fi
  mode="$(inspect_label "$name" lockin.harness.mode)"
  [[ -n "$mode" ]] || mode=copy
  if ! wait_boot "$serial" "$name" "$(boot_timeout_for "$mode")"; then
    dump_fail "$name"
    exit 1
  fi
}

cmd_status() {
  pick_engine
  local id shard mode state serial found=0
  while read -r id; do
    [[ -z "$id" ]] && continue
    found=1
    shard="$(inspect_label "$id" lockin.harness.shard)"
    mode="$(inspect_label "$id" lockin.harness.mode)"
    state="$("$ENGINE" inspect -f '{{.State.Status}}' "$id" 2>/dev/null || true)"
    if [[ "$shard" =~ ^[0-9]+$ ]]; then
      serial="$(serial_for "$shard")"
    else
      serial="?"
    fi
    printf '%s shard=%s mode=%s serial=%s state=%s\n' \
      "$("$ENGINE" inspect -f '{{.Name}}' "$id")" "$shard" "$mode" "$serial" "$state"
  done < <("$ENGINE" ps -aq --filter label=lockin.harness.shard)
  if (( found == 0 )); then
    echo "no lockin-harness containers"
  fi
}

cmd_shell() {
  require_shard
  pick_engine
  ensure_adb
  ensure_keys
  local serial
  serial="$(serial_for "$SHARD")"
  adb_connect "$serial"
  if [[ $# -eq 0 ]]; then
    exec env ADB_VENDOR_KEYS="$KEYFILE" "$ADB" -s "$serial" shell
  fi
  exec env ADB_VENDOR_KEYS="$KEYFILE" "$ADB" -s "$serial" shell "$@"
}

cmd_console() {
  require_shard
  pick_engine
  local name
  name="$(container_name "$SHARD")"
  if ! is_running "$name"; then
    log "$name is not running"
    exit 1
  fi
  emu_console "$name" "$*"
}

cmd_adb() {
  require_shard
  pick_engine
  ensure_adb
  ensure_keys
  local serial
  serial="$(serial_for "$SHARD")"
  adb_connect "$serial"
  exec env ADB_VENDOR_KEYS="$KEYFILE" "$ADB" -s "$serial" "$@"
}

SHARD="${SHARD:-0}"
POSITIONAL=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --shard)
      [[ $# -ge 2 ]] || { log "--shard needs a value"; exit 1; }
      SHARD="$2"
      shift 2
      ;;
    --shard=*)
      SHARD="${1#*=}"
      shift
      ;;
    --golden)
      GOLDEN=1
      shift
      ;;
    --wipe-data)
      WIPE_DATA=1
      shift
      ;;
    --snapshot)
      [[ $# -ge 2 ]] || { log "--snapshot needs a value"; exit 1; }
      SNAPSHOT="$2"
      shift 2
      ;;
    --snapshot=*)
      SNAPSHOT="${1#*=}"
      shift
      ;;
    --help | -h)
      usage
      exit 0
      ;;
    --)
      shift
      POSITIONAL+=("$@")
      break
      ;;
    -*)
      log "unknown flag $1"
      usage >&2
      exit 1
      ;;
    *)
      POSITIONAL+=("$1")
      shift
      ;;
  esac
done

if [[ ${#POSITIONAL[@]} -eq 0 ]]; then
  usage >&2
  exit 1
fi
set -- "${POSITIONAL[@]}"
cmd="$1"
shift

case "$cmd" in
  build)
    pick_engine
    ensure_image
    ;;
  serial)
    require_shard
    serial_for "$SHARD"
    ;;
  status) cmd_status ;;
  wait-boot) cmd_wait_boot ;;
  up) cmd_up ;;
  down) cmd_down ;;
  up-many) cmd_up_many "${1:-}" ;;
  down-all) cmd_down_all ;;
  snapshot-save) cmd_snapshot_save "${1:-}" ;;
  snapshot-load) cmd_snapshot_load "${1:-}" ;;
  console) cmd_console "$@" ;;
  shell) cmd_shell "$@" ;;
  adb) cmd_adb "$@" ;;
  *)
    log "unknown command $cmd"
    usage >&2
    exit 1
    ;;
esac
