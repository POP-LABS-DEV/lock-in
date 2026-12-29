#!/usr/bin/env bash
# Format staged Rust and Dart source files, then re-stage them into this commit.
#
# Formatter failures warn and the commit continues. Failing to re-stage aborts it.
# Skip: git commit --no-verify  |  SKIP_PRE_COMMIT=1 git commit
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "${SKIP_PRE_COMMIT:-}" == 1 || "${SKIP_PRE_COMMIT:-}" == true ]]; then
  exit 0
fi

warn() {
  echo "pre-commit: $*" >&2
}

abort_commit() {
  warn "$*"
  warn "commit aborted. Fix formatting, stage the result, and retry."
  exit 1
}

STAGED="$(git -C "$ROOT" diff --cached --name-only --diff-filter=ACM 2>/dev/null || true)"
if [[ -z "$STAGED" ]]; then
  exit 0
fi

rust_files=()
dart_files=()

while IFS= read -r path; do
  [[ -z "$path" ]] && continue
  if [[ "$path" == *.rs ]]; then
    rust_files+=("$path")
  elif [[ "$path" == app/*.dart && "$path" != */src/gen/* && "$path" != *.g.dart && "$path" != *.freezed.dart ]]; then
    dart_files+=("$path")
  fi
done <<< "$STAGED"

assert_worktree_matches_index() {
  local path
  for path in "$@"; do
    if ! git -C "$ROOT" diff --quiet -- "$path" 2>/dev/null; then
      warn "unstaged changes remain on $path after format"
      return 1
    fi
  done
  return 0
}

format_rust() {
  [[ ${#rust_files[@]} -eq 0 ]] && return 0

  if ! command -v rustfmt >/dev/null 2>&1; then
    warn "rustfmt not found. Skipping Rust format."
    return 0
  fi

  local abs_files=()
  local path
  for path in "${rust_files[@]}"; do
    abs_files+=("$ROOT/$path")
  done

  echo "pre-commit: rustfmt (${#rust_files[@]} file(s))"
  if ! rustfmt --edition 2024 "${abs_files[@]}"; then
    warn "rustfmt failed. Commit will proceed. Fix with: just core format"
    return 0
  fi

  if ! git -C "$ROOT" add -- "${rust_files[@]}"; then
    warn "failed to re-stage formatted Rust"
    return 1
  fi
  echo "pre-commit: re-staged ${#rust_files[@]} Rust file(s)"
  assert_worktree_matches_index "${rust_files[@]}"
}

format_dart() {
  [[ ${#dart_files[@]} -eq 0 ]] && return 0

  if ! command -v dart >/dev/null 2>&1; then
    warn "dart not found. Skipping Dart format."
    return 0
  fi

  local abs_files=()
  local path
  for path in "${dart_files[@]}"; do
    abs_files+=("$ROOT/$path")
  done

  echo "pre-commit: dart format (${#dart_files[@]} file(s))"
  if ! dart format "${abs_files[@]}"; then
    warn "dart format failed. Commit will proceed. Fix with: just app format"
    return 0
  fi

  if ! git -C "$ROOT" add -- "${dart_files[@]}"; then
    warn "failed to re-stage formatted Dart"
    return 1
  fi
  echo "pre-commit: re-staged ${#dart_files[@]} Dart file(s)"
  assert_worktree_matches_index "${dart_files[@]}"
}

if ! format_rust || ! format_dart; then
  abort_commit "could not include formatted changes in the commit"
fi

exit 0
