#!/usr/bin/env bash
# Pre-push runs the workspace gate against the tip being pushed.
# Dirty files in the main checkout are left alone: just check runs in a
# detached worktree so analyze/format cannot see or rewrite WIP.
set -euo pipefail

if [[ "${SKIP_PRE_PUSH:-}" == 1 || "${SKIP_PRE_PUSH:-}" == true ]]; then
  exit 0
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if git rev-parse --abbrev-ref '@{u}' >/dev/null 2>&1; then
  git fetch origin --quiet
  behind="$(git rev-list --count HEAD..'@{u}' 2>/dev/null || echo 0)"
  if [[ "${behind}" -gt 0 ]]; then
    echo "pre-push: branch is ${behind} commit(s) behind @{u}. Run: git pull --rebase" >&2
    exit 1
  fi
fi

# Tips being pushed (one line per ref from git). Fallback: HEAD.
tips=()
zero=0000000000000000000000000000000000000000
while read -r _local_ref local_sha _remote_ref _remote_sha; do
  [[ -z "${local_sha:-}" ]] && continue
  [[ "$local_sha" == "$zero" ]] && continue
  tips+=("$local_sha")
done
if [[ ${#tips[@]} -eq 0 ]]; then
  tips+=("$(git rev-parse HEAD)")
fi

# Deduplicate while keeping order.
declare -A seen=()
unique=()
for tip in "${tips[@]}"; do
  [[ -n "${seen[$tip]:-}" ]] && continue
  seen[$tip]=1
  unique+=("$tip")
done

echo "pre-push: just check on pushed tip(s) in a worktree (skip: SKIP_PRE_PUSH=1 or git push --no-verify)"

work=
cleanup() {
  if [[ -n "$work" && -d "$work" ]]; then
    git -C "$ROOT" worktree remove --force "$work" >/dev/null 2>&1 || rm -rf "$work"
  fi
}
trap cleanup EXIT

for tip in "${unique[@]}"; do
  work="$(mktemp -d "${TMPDIR:-/tmp}/lockin-pre-push.XXXXXX")"
  echo "pre-push: checking $(git rev-parse --short "$tip") in $work"
  git worktree add --detach "$work" "$tip" >/dev/null
  # Reuse host build caches so the gate is not a cold rebuild.
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
  # Seed generated trees from the main checkout when present. A brand-new
  # worktree has none, and extensions' postinstall needs wire_pb.
  for rel in \
    extensions/src/gen \
    app/packages/lockin_proto/lib/src/gen \
    app/apps/lockin/android/gradlew \
    app/apps/lockin/android/gradle/wrapper/gradle-wrapper.jar \
    app/apps/lockin/android/local.properties \
    app/packages/lockin_enforcer/android/src/main/gen \
    app/packages/lockin_enforcer/android/src/main/jniLibs
  do
    if [[ -e "$ROOT/$rel" && ! -e "$work/$rel" ]]; then
      mkdir -p "$(dirname "$work/$rel")"
      cp -a "$ROOT/$rel" "$work/$rel"
    fi
  done
  # Flutter tests look for target/debug next to Cargo.toml. Cargo itself
  # writes to CARGO_TARGET_DIR, which is the host tree.
  if [[ ! -e "$work/target" && -d "$CARGO_TARGET_DIR" ]]; then
    ln -s "$CARGO_TARGET_DIR" "$work/target"
  fi
  just --justfile "$work/justfile" --working-directory "$work" check
  git -C "$ROOT" worktree remove --force "$work" >/dev/null
  work=
done
