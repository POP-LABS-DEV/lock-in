#!/usr/bin/env bash
# Layout and docs ceiling. The rest of the gate is `just check`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

fail() {
  echo "check: $*" >&2
  exit 1
}

for dir in android common desktop extension web packaging metadata; do
  if [[ -e "$ROOT/$dir" ]]; then
    fail "$dir does not belong at the repo root."
  fi
done

for dir in proto crates server app extensions; do
  [[ -d "$ROOT/$dir" ]] || fail "$dir/ is missing."
done
grep -q '^name = "lockin-relay"' "$ROOT/server/Cargo.toml" ||
  fail "server/ at the root must be lockin-relay."

docs="$ROOT/docs"
[[ -d "$docs" ]] || fail "docs/ is missing."

allowed=(architecture.md contracts.md enforcement.md guardrails.md)
while IFS= read -r rel; do
  [[ -z "$rel" ]] && continue
  ok=false
  for name in "${allowed[@]}"; do
    if [[ "$rel" == "$name" ]]; then
      ok=true
      break
    fi
  done
  if ! $ok; then
    fail "docs/$rel is outside architecture.md, contracts.md, enforcement.md, and guardrails.md."
  fi
done < <(find "$docs" -mindepth 1 -printf '%P\n')

for name in "${allowed[@]}"; do
  [[ -f "$docs/$name" ]] || fail "docs/$name is missing."
done

echo "check: layout ok (docs ceiling holds)"
