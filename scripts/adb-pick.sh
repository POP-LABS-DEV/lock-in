#!/usr/bin/env bash
# Online adb devices for `just app install/start/stop/log`. Sourced by just-run.sh.
# `scripts/adb-pick.sh --test` checks the parser without opening a window.

# stdin: `adb devices -l`. stdout: serial<TAB>model for state=device.
parse_adb_online() {
  awk 'NR > 1 && $2 == "device" {
    model = ""
    for (i = 3; i <= NF; i++) {
      if ($i ~ /^model:/) {
        model = substr($i, 7)
        gsub(/_/, " ", model)
      }
    }
    if (model == "") model = $1
    print $1 "\t" model
  }'
}

# $1 is zenity's checklist output. Remaining args are serial<TAB>model rows.
# Sets the global ADB_SERIALS array. An "All phones" row means every row.
apply_pick() {
  local choice="$1"
  shift
  local -a rows=("$@")
  local -a items=()
  local item serial all=0
  ADB_SERIALS=()
  IFS='|' read -ra items <<< "$choice"
  for item in "${items[@]}"; do
    if [[ "$item" == "All phones" ]]; then
      all=1
      continue
    fi
    serial="${item%% *}"
    if [[ -n "$serial" ]]; then
      ADB_SERIALS+=("$serial")
    fi
  done
  if [[ "$all" == 1 ]]; then
    ADB_SERIALS=()
    local row
    for row in "${rows[@]}"; do
      ADB_SERIALS+=("${row%%$'\t'*}")
    done
  fi
}

pick_adb_serials() {
  local raw row serial model
  ADB_SERIALS=()
  raw="$(adb devices -l 2>/dev/null || true)"
  local -a rows=()
  mapfile -t rows < <(printf '%s\n' "$raw" | parse_adb_online)
  if [[ ${#rows[@]} -lt 2 ]]; then
    if [[ ${#rows[@]} -eq 1 ]]; then
      ADB_SERIALS=("${rows[0]%%$'\t'*}")
    fi
    return 0
  fi

  local -a args=(
    zenity --list --checklist
    --title="Lock-In devices"
    --text="Every phone starts checked. Uncheck any you want to skip, then OK. That is install on all of them."
    --column="Install" --column="Phone"
    --separator='|'
    --width=560 --height=320
  )
  for row in "${rows[@]}"; do
    serial="${row%%$'\t'*}"
    model="${row#*$'\t'}"
    args+=(TRUE "${serial}  ${model}")
  done

  local choice
  if command -v zenity >/dev/null && { [[ -n "${WAYLAND_DISPLAY:-}" ]] || [[ -n "${DISPLAY:-}" ]]; }; then
    choice="$("${args[@]}")" || { echo "device pick cancelled" >&2; return 1; }
  else
    choice="$(prompt_adb_serials "${rows[@]}")" || return 1
  fi
  [[ -n "$choice" ]] || { echo "device pick cancelled" >&2; return 1; }
  apply_pick "$choice" "${rows[@]}"
  [[ ${#ADB_SERIALS[@]} -gt 0 ]] || { echo "device pick cancelled" >&2; return 1; }

  local names=""
  for serial in "${ADB_SERIALS[@]}"; do
    model="$serial"
    for row in "${rows[@]}"; do
      if [[ "${row%%$'\t'*}" == "$serial" ]]; then
        model="${row#*$'\t'}"
        break
      fi
    done
    names+="${names:+, }${model}"
  done
  echo "==> phones: ${names}"
}

# Prints a zenity-shaped choice string on stdout. Numbers, or Enter / a for all.
prompt_adb_serials() {
  local -a rows=("$@")
  local i=1 row ans n choice=""
  echo "Multiple phones are on adb. Enter numbers, or press Enter for all." >&2
  echo "  a) All phones" >&2
  for row in "${rows[@]}"; do
    echo "  $i) ${row#*$'\t'}  (${row%%$'\t'*})" >&2
    i=$((i + 1))
  done
  if [[ ! -t 0 ]]; then
    echo "No terminal for the device picker. Set ADB_SERIAL=." >&2
    return 1
  fi
  read -r -p "> " ans || return 1
  if [[ -z "$ans" || "$ans" == "a" || "$ans" == "all" ]]; then
    printf '%s\n' "All phones"
    return 0
  fi
  for n in $ans; do
    if [[ ! "$n" =~ ^[0-9]+$ ]] || ((n < 1 || n > ${#rows[@]})); then
      echo "No device numbered $n" >&2
      return 1
    fi
    row="${rows[$((n - 1))]}"
    choice+="${choice:+|}${row%%$'\t'*}  ${row#*$'\t'}"
  done
  printf '%s\n' "$choice"
}

if [[ "${BASH_SOURCE[0]}" == "$0" && "${1:-}" == "--test" ]]; then
  set -euo pipefail
  sample='List of devices attached
TESTSERIAL0002         device usb:1-4 product:panther model:Pixel_7 device:panther transport_id:4
emulator-5554          offline transport_id:2
abc                    unauthorized
adb-TESTSERIAL0001-test01._adb-tls-connect._tcp device product:grizzly model:Pixel_11_Pro device:grizzly transport_id:1
'
  got="$(printf '%s\n' "$sample" | parse_adb_online)"
  want=$'TESTSERIAL0002\tPixel 7\nadb-TESTSERIAL0001-test01._adb-tls-connect._tcp\tPixel 11 Pro'
  [[ "$got" == "$want" ]] || { printf 'parse mismatch:\n%q\n' "$got" >&2; exit 1; }

  rows=(
    $'TESTSERIAL0002\tPixel 7'
    $'adb-TESTSERIAL0001-test01._adb-tls-connect._tcp\tPixel 11 Pro'
  )
  apply_pick 'All phones|TESTSERIAL0002  Pixel 7' "${rows[@]}"
  [[ ${#ADB_SERIALS[@]} -eq 2 && "${ADB_SERIALS[0]}" == "TESTSERIAL0002" ]] || exit 1
  apply_pick 'TESTSERIAL0002  Pixel 7' "${rows[@]}"
  [[ ${#ADB_SERIALS[@]} -eq 1 && "${ADB_SERIALS[0]}" == "TESTSERIAL0002" ]] || exit 1
  apply_pick 'All phones' "${rows[@]}"
  [[ ${#ADB_SERIALS[@]} -eq 2 ]] || exit 1
  echo "adb-pick: ok"
fi
