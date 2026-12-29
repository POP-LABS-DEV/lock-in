#!/usr/bin/env bash
# Run one cargo test suite. When cargo-llvm-cov and llvm-tools are installed,
# also write target/coverage/<suite>.lcov. `just stats` reads that file and
# does not run the tests. Without the tool, the tests still run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

suite="${1:-}"
shift || true
if [[ "${1:-}" == "--" ]]; then
  shift
fi
if [[ ! "$suite" =~ ^[a-z0-9-]+$ ]]; then
  echo "rust-test: suite name must be [a-z0-9-]+" >&2
  exit 1
fi
if [[ $# -eq 0 ]]; then
  echo "rust-test: missing cargo test arguments" >&2
  exit 1
fi

out="target/coverage/${suite}.lcov"
mkdir -p target/coverage

# Offload runs the tests on the builder. The lcov file is written here, so
# coverage stays on the local switch and is not uploaded.
if [[ "${CO_MODE:-}" != "local" ]] || ! command -v cargo-llvm-cov >/dev/null 2>&1 \
  || ! rustup component list --installed 2>/dev/null | grep -q 'llvm-tools'; then
  if [[ "${CO_MODE:-}" == "local" ]]; then
    echo "==> cargo test ($suite); no coverage file (install cargo-llvm-cov and llvm-tools-preview)" >&2
  else
    echo "==> cargo test ($suite)"
  fi
  cargo test "$@"
else
  echo "==> cargo llvm-cov ($suite) -> $out"
  # cargo clean refuses a target directory whose cache tag is missing.
  # cargo-llvm-cov cleans this directory before the coverage run.
  cov_target="target/llvm-cov-target"
  if [[ -d "$cov_target" ]]; then
    signature="Signature: 8a477f597d28d172789f06886806bc55"
    tag="$cov_target/CACHEDIR.TAG"
    if [[ ! -f "$tag" ]] || [[ "$(head -n 1 "$tag")" != "$signature" ]]; then
      printf '%s\n# This file is a cache directory tag created by cargo.\n# For information about cache directory tags see https://bford.info/cachedir/\n' \
        "$signature" > "$tag"
    fi
  fi
  cargo llvm-cov --lcov --output-path "$out" "$@"
fi
