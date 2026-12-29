#!/usr/bin/env bash
# `just <domain> <action…>` and `just <domain> <action> KEY=value`.
# v1 domains go to scripts/run.sh. v2 domains run `just <domain>-<action>`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

kind="${1:-}"
domain="${2:-}"
if [[ "$kind" != v1 && "$kind" != v2 ]] || [[ -z "$domain" ]]; then
  echo "usage: just-run.sh v1|v2 <domain> <action…>" >&2
  exit 1
fi
shift 2

words=()
for word in "$@"; do
  if [[ "$word" == --debug ]]; then
    export DEBUG=1
    continue
  fi
  if [[ "$word" =~ ^[A-Za-z_][A-Za-z0-9_]*= ]]; then
    export "$word"
    continue
  fi
  words+=("$word")
done

if [[ ${#words[@]} -eq 0 ]]; then
  echo "usage: just $domain <action> [action…]" >&2
  echo "       just --list" >&2
  exit 1
fi

if [[ "$kind" == v1 ]]; then
  exec "$ROOT/scripts/run.sh" "$domain" "${words[@]}"
fi

if [[ "$domain" == app || "$domain" == linux || "$domain" == macos || "$domain" == ios ]]; then
  for word in "${words[@]}"; do
    if [[ "$word" == release ]]; then
      export RELEASE=1
    fi
  done
fi

if [[ "$domain" == app ]]; then
  wants_device=0
  for word in "${words[@]}"; do
    case "$word" in
      install|start|stop|log) wants_device=1 ;;
    esac
  done
  if [[ "$wants_device" == 1 && -z "${ADB_SERIAL:-}" && "${DRY:-}" != 1 ]]; then
    # shellcheck source=scripts/adb-pick.sh
    source "$ROOT/scripts/adb-pick.sh"
    pick_adb_serials
    export LOCKIN_ADB_PICKED=1
    if [[ ${#ADB_SERIALS[@]} -gt 0 ]]; then
      joined="$(IFS=,; echo "${ADB_SERIALS[*]}")"
      export LOCKIN_ADB_SERIALS="$joined"
    fi
  fi
fi

if [[ "${DRY:-}" == 1 ]]; then
  echo "==> just $domain ${words[*]}"
  exit 0
fi

for word in "${words[@]}"; do
  recipe="${domain}-${word}"
  if ! just --show "$recipe" >/dev/null 2>&1; then
    echo "error: just $domain $word is not a command. See: just --list" >&2
    exit 1
  fi
  just "$recipe"
done
