#!/usr/bin/env bash
# Point git at repo-managed hooks (.githooks/).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "error: not a git repository" >&2
  exit 1
fi

chmod +x \
  "$ROOT/.githooks/pre-commit" \
  "$ROOT/.githooks/pre-push" \
  "$ROOT/scripts/pre-commit.sh" \
  "$ROOT/scripts/pre-push.sh" \
  "$ROOT/scripts/install-hooks.sh" \
  "$ROOT/scripts/check.sh" \
  "$ROOT/scripts/run.sh" \
  "$ROOT/scripts/just-run.sh"
git -C "$ROOT" config core.hooksPath .githooks

echo "Installed git hooks (core.hooksPath=.githooks)"
echo "  pre-commit: format staged v1 Android/common Kotlin and v1 server Rust"
echo "  pre-push:   just check in a worktree of the tip (dirty tree untouched)"
echo "  skip once:  git commit --no-verify / git push --no-verify"
echo "  skip env:   SKIP_PRE_COMMIT=1 git commit  |  SKIP_PRE_PUSH=1 git push"
