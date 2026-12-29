#!/usr/bin/env bash
# Legacy v1 dispatcher stub. All active commands are recipes in the root justfile.
set -euo pipefail

usage() {
  echo "usage: just <domain…> <action…>" >&2
  echo "       just --list" >&2
  exit 1
}

if [[ $# -eq 0 ]]; then
  usage
fi

V2_DOMAINS=(proto core api author app linux macos ios dashboard gallery ext harness release publish)
for word in "${V2_DOMAINS[@]}"; do
  if [[ "$1" == "$word" ]]; then
    echo "error: '$1' is a just command. Run: just $*" >&2
    exit 1
  fi
done

if [[ "$1" == check || "$1" == hooks || "$1" == stats ]]; then
  echo "error: '$1' is a just command. Run: just $*" >&2
  exit 1
fi

echo "error: legacy v1 commands have been removed. Run 'just --list' for available commands." >&2
exit 1
