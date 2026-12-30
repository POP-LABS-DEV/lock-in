#!/usr/bin/env bash
# Helpers sourced by just recipes. Not a command.
# shellcheck shell=bash

LOCKIN_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$LOCKIN_ROOT/app"
ENFORCER="$APP/packages/lockin_enforcer"
EXT="$LOCKIN_ROOT/extensions"
APP_ID="${LOCKIN_APP_ID:-${APP_ID:-chrisalexanderpop.lockin.app}}"
APP_NAMESPACE="${LOCKIN_APP_NAMESPACE:-chrisalexanderpop.lockin.app}"
ACTIVITY="${LOCKIN_ACTIVITY:-dev.lockin.v2.MainActivity}"
APK_DEBUG="$APP/apps/lockin/build/app/outputs/flutter-apk/app-prod-debug.apk"
APK_RELEASE="$APP/apps/lockin/build/app/outputs/flutter-apk/app-prod-release.apk"

export PATH="$HOME/.pub-cache/bin:$PATH"

load_adb_serials() {
  ADB_SERIALS=()
  if [[ -n "${LOCKIN_ADB_SERIALS:-}" ]]; then
    IFS=',' read -ra ADB_SERIALS <<< "${LOCKIN_ADB_SERIALS}"
  elif [[ -n "${ADB_SERIAL:-}" ]]; then
    ADB_SERIALS=("$ADB_SERIAL")
  fi
}

# Prompt when several phones are online, unless the caller already picked
# (LOCKIN_ADB_PICKED) or named ADB_SERIAL.
ensure_adb_pick() {
  if [[ -n "${ADB_SERIAL:-}" || -n "${LOCKIN_ADB_PICKED:-}" ]]; then
    load_adb_serials
    return 0
  fi
  # shellcheck source=scripts/adb-pick.sh
  source "$LOCKIN_ROOT/scripts/adb-pick.sh"
  pick_adb_serials
  export LOCKIN_ADB_PICKED=1
  if [[ ${#ADB_SERIALS[@]} -gt 0 ]]; then
    local joined
    joined="$(IFS=,; echo "${ADB_SERIALS[*]}")"
    export LOCKIN_ADB_SERIALS="$joined"
  fi
}

adb_cmd() {
  load_adb_serials
  if [[ ${#ADB_SERIALS[@]} -eq 0 ]]; then
    adb "$@"
    return
  fi
  local serial
  for serial in "${ADB_SERIALS[@]}"; do
    adb -s "$serial" "$@"
  done
}

copy_libcxx_shared() {
  local ndk="${ANDROID_NDK_HOME:-}"
  if [[ -z "$ndk" ]]; then
    ndk=$(find "$HOME/Android/Sdk/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -1)
  fi
  local prebuilt="$ndk/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib"
  local pair dest triple src
  for pair in arm64-v8a:aarch64-linux-android x86_64:x86_64-linux-android; do
    dest="${pair%%:*}"
    triple="${pair##*:}"
    src="$prebuilt/$triple/libc++_shared.so"
    if [[ ! -f "$src" ]]; then
      echo "libc++_shared.so missing for $triple" >&2
      exit 1
    fi
    cp "$src" "$ENFORCER/android/src/main/jniLibs/$dest/libc++_shared.so"
  done
}

pigeon_generate() {
  (cd "$ENFORCER" && dart run pigeon --input pigeons/enforcer_api.dart)
  (cd "$ENFORCER" && dart run pigeon --input "$LOCKIN_ROOT/app/apps/lockin/pigeons/device_api.dart")
  mkdir -p "$ENFORCER/ios/Classes"
  python3 "$LOCKIN_ROOT/scripts/ios-pigeon-dedupe.py"
}

flutter_packages() {
  local pubspec
  for pubspec in "$APP"/apps/*/pubspec.yaml "$APP"/packages/*/pubspec.yaml; do
    [[ -d "$(dirname "$pubspec")/test" ]] && dirname "$pubspec"
  done
}

dart_sources() {
  find "$APP/apps" "$APP/packages" -name '*.dart' \
    -not -path '*/.dart_tool/*' -not -path '*/build/*' \
    -not -path '*/lib/src/gen/*' -not -name '*.g.dart'
}

flutter_test_all() {
  # Ensure debug Rust helpers expected by Flutter integration/contract tests exist
  # on fresh checkouts.
  local bin_dir="$LOCKIN_ROOT/target/debug"
  if [[ ! -x "$bin_dir/lockin-envelope" || ! -x "$bin_dir/lockin-relay" || ! -x "$bin_dir/lockin-author" || ! -x "$bin_dir/lockind-macos" ]]; then
    cargo build -q --manifest-path "$LOCKIN_ROOT/Cargo.toml" \
      -p lockin-crypto --all-features --bin lockin-envelope \
      -p lockin-relay --bins \
      -p lockin-macos --bin lockind-macos
  fi
  local dir rel
  while IFS= read -r dir; do
    rel="${dir#"$LOCKIN_ROOT"/}"
    if grep -q 'sdk: flutter' "$dir/pubspec.yaml"; then
      echo "==> ($rel) flutter test --exclude-tags golden --coverage"
      (cd "$dir" && flutter test --reporter=failures-only --exclude-tags golden --coverage)
    else
      echo "==> ($rel) dart test --coverage"
      (cd "$dir" && mkdir -p coverage && dart test --reporter=failures-only --coverage=coverage/dart)
      (cd "$dir" && dart run coverage:format_coverage --lcov \
        --in=coverage/dart \
        --out=coverage/lcov.info \
        --package=. \
        --report-on=lib)
    fi
  done < <(flutter_packages)
}

enable_screen_debug() {
  if [[ "${DEBUG:-}" == 1 || "${LOCKIN_SCREEN_DEBUG:-}" == 1 ]]; then
    export LOCKIN_SCREEN_DEBUG=1
  fi
}

# Loads optional update-feed --dart-define flags from env / repo .env / catalog/release-pubkey.txt.
append_update_dart_defines() {
  local -n _cmd=$1
  local env_file="$LOCKIN_ROOT/.env"
  local repo="${LOCKIN_UPDATE_REPO:-}"
  local token="${LOCKIN_UPDATE_TOKEN:-}"
  if [[ -f "$env_file" ]]; then
    local line trimmed key val
    while IFS= read -r line || [[ -n "$line" ]]; do
      trimmed="${line#"${line%%[![:space:]]*}"}"
      [[ -z "$trimmed" || "$trimmed" == \#* || "$trimmed" != *=* ]] && continue
      key="${trimmed%%=*}"
      val="${trimmed#*=}"
      key="${key%"${key##*[![:space:]]}"}"
      val="${val#"${val%%[![:space:]]*}"}"
      val="${val%"${val##*[![:space:]]}"}"
      if [[ ( "$val" == \"*\" && "$val" == *\" ) || ( "$val" == \'*\' && "$val" == *\' ) ]]; then
        val="${val:1:${#val}-2}"
      fi
      if [[ "$key" == "LOCKIN_UPDATE_REPO" && -z "$repo" ]]; then
        repo="$val"
      elif [[ "$key" == "LOCKIN_UPDATE_TOKEN" && -z "$token" ]]; then
        token="$val"
      fi
    done < "$env_file"
  fi
  local pubkey=""
  if [[ -f "$LOCKIN_ROOT/catalog/release-pubkey.txt" ]]; then
    pubkey="$(grep -v '^[[:space:]]*#' "$LOCKIN_ROOT/catalog/release-pubkey.txt" | tr -d '[:space:]')"
  fi
  if [[ -f "$LOCKIN_ROOT/VERSION" ]]; then
    local full ver build
    full="$(tr -d '[:space:]' < "$LOCKIN_ROOT/VERSION")"
    ver="${full%%+*}"
    build="${full##*+}"
    [[ -n "$ver" ]] && _cmd+=("--dart-define=LOCKIN_APP_VERSION=$ver")
    [[ -n "$build" ]] && _cmd+=("--dart-define=LOCKIN_APP_BUILD=$build")
  fi
  [[ -n "$repo" ]] && _cmd+=("--dart-define=LOCKIN_UPDATE_REPO=$repo")
  if [[ -n "$token" ]]; then
    _cmd+=("--dart-define=LOCKIN_UPDATE_TOKEN=$token")
  fi
  [[ -n "$pubkey" ]] && _cmd+=("--dart-define=LOCKIN_UPDATE_PUBKEY=$pubkey")
}

# mode: debug-apk, release-apk, release-aab
flutter_prod() {
  local mode="$1"
  enable_screen_debug
  local -a cmd
  case "$mode" in
    debug-apk) cmd=(flutter build apk --debug --flavor prod) ;;
    release-apk) cmd=(flutter build apk --release --flavor prod) ;;
    release-aab) cmd=(flutter build appbundle --release --flavor prod) ;;
    *)
      echo "unknown flutter mode $mode" >&2
      return 1
      ;;
  esac
  if [[ "${LOCKIN_SCREEN_DEBUG:-}" == 1 ]]; then
    cmd+=(--dart-define=LOCKIN_SCREEN_DEBUG=true)
  fi
  append_update_dart_defines cmd
  (cd "$APP/apps/lockin" && "${cmd[@]}")
}

# $1 is a nameref to the cargo arg array. SCENARIO is a comma list.
# SHARDS defaults to 1 so a bare `just harness run` still passes --shards.
harness_run_args() {
  local -n _out=$1
  local -a raw=()
  local id
  if [[ -n "${SCENARIO:-}" ]]; then
    IFS=',' read -ra raw <<< "$SCENARIO"
    for id in "${raw[@]}"; do
      id="${id#"${id%%[![:space:]]*}"}"
      id="${id%"${id##*[![:space:]]}"}"
      [[ -n "$id" ]] && _out+=(--scenario "$id")
    done
  fi
  [[ -n "${TAG:-}" ]] && _out+=(--tag "$TAG")
  [[ -n "${VECTOR:-}" ]] && _out+=(--vector "$VECTOR")
  [[ -n "${REPEAT:-}" ]] && _out+=(--repeat "$REPEAT")
  _out+=(--shards "${SHARDS:-1}")
  if [[ "${KEEP:-}" == 1 ]]; then
    _out+=(--keep)
  fi
}
