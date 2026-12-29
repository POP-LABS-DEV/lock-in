#!/usr/bin/env bash
# Lock-In v2 release driver: init-keys, bump, local, cloud.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Load repo .env if present (without overriding already-exported env vars).
if [[ -f "$ROOT/.env" ]]; then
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
    if [[ -z "${!key:-}" ]]; then
      export "$key=$val"
    fi
  done < "$ROOT/.env"
fi

action="${1:-}"
if [[ -z "$action" ]]; then
  echo "usage: release.sh init-keys|bump|local|cloud" >&2
  exit 1
fi

DEFAULT_KEY_PATH="$HOME/.android/lockin-release-ed25519.key"
PUBKEY_FILE="$ROOT/catalog/release-pubkey.txt"

read_pubkey() {
  grep -v '^[[:space:]]*#' "$PUBKEY_FILE" 2>/dev/null | tr -d '[:space:]' || true
}

require_clean_git() {
  if [[ "${ALLOW_DIRTY:-}" == 1 ]]; then
    return 0
  fi
  if [[ -n "$(git status --porcelain)" ]]; then
    echo "release: git working tree is dirty. Commit or stash changes first (or set ALLOW_DIRTY=1)." >&2
    exit 1
  fi
}

resolve_version_args() {
  VERSION_ARGS=()
  if [[ -n "${VERSION:-}" ]]; then
    VERSION_ARGS=(--version "$VERSION")
  elif [[ -n "${BUMP:-}" ]]; then
    VERSION_ARGS=(--bump "$BUMP")
  else
    local current
    current="$(python3 "$ROOT/scripts/release-version.py" --print-current)"
    echo "release: specify VERSION=X.Y.Z or BUMP=patch|minor|major (current: $current)" >&2
    exit 1
  fi
}

cmd_init_keys() {
  local key_path="${LOCKIN_RELEASE_SIGNING_KEY_FILE:-$DEFAULT_KEY_PATH}"
  local force_flag=()
  if [[ "${FORCE:-}" == 1 ]]; then
    force_flag=(--force)
  fi
  local pub
  pub="$(CO_MODE=local cargo run -q -p lockin-crypto --bin lockin-release-sign -- \
    keygen --out "$key_path" --pubkey-out "$PUBKEY_FILE" "${force_flag[@]}")"
  cat <<EOF
Generated Ed25519 release signing keypair:
  Private key (0600, keep secret!): $key_path
  Public key (checked into repo):   $PUBKEY_FILE
  Public key hex:                   $pub

Next one-time setup steps:
  1. Create private GitHub repo: Chris-Alexander-Pop/lock-in-releases
  2. Create a fine-grained PAT scoped ONLY to lock-in-releases (Contents: Read-only)
  3. Add to .env:
       LOCKIN_UPDATE_REPO=Chris-Alexander-Pop/lock-in-releases
       LOCKIN_UPDATE_TOKEN=github_pat_...
       LOCKIN_RELEASE_SIGNING_KEY_FILE=$key_path
  4. For 'just release cloud', add these GitHub Actions secrets to POP-LABS-DEV/lock-in:
       - LOCKIN_UPDATE_REPO (or repo var)
       - LOCKIN_UPDATE_TOKEN (Contents: Read-only on lock-in-releases)
       - LOCKIN_RELEASES_PUSH_TOKEN (Contents: Read & Write on lock-in-releases)
       - LOCKIN_RELEASE_SIGNING_KEY (contents of $key_path)
       - LOCKIN_KEYSTORE_BASE64, LOCKIN_KEYSTORE_PASSWORD, LOCKIN_KEY_ALIAS, LOCKIN_KEY_PASSWORD
       - LOCKIN_CRX_PEM_BASE64 (optional, for stable Chromium extension ID)
EOF
}

cmd_bump() {
  resolve_version_args
  local remote_flag=()
  if [[ "${NO_REMOTE_CHECK:-}" == 1 ]]; then
    remote_flag=(--no-remote-check)
  fi
  local dry_flag=()
  if [[ "${DRY:-}" == 1 ]]; then
    dry_flag=(--dry-run)
  fi
  python3 "$ROOT/scripts/release-version.py" "${VERSION_ARGS[@]}" "${remote_flag[@]}" "${dry_flag[@]}"
}

commit_and_tag() {
  local ver="$1"
  local tag="v$ver"
  git add \
    VERSION \
    Cargo.toml \
    Cargo.lock \
    app/apps/lockin/pubspec.yaml \
    crates/lockin-linux/packaging/PKGBUILD \
    app/apps/lockin/android/wear/build.gradle.kts
  git commit -m "release: $tag"
  git tag -a "$tag" -m "Release $tag"
}

cmd_local() {
  require_clean_git
  resolve_version_args

  local repo="${LOCKIN_UPDATE_REPO:-}"
  if [[ -z "$repo" || "$repo" != */* ]]; then
    echo "release local: LOCKIN_UPDATE_REPO must be in OWNER/REPO format (e.g. Chris-Alexander-Pop/lock-in-releases), got '$repo'" >&2
    exit 1
  fi
  if [[ -z "${LOCKIN_UPDATE_TOKEN:-}" ]]; then
    echo "release local: LOCKIN_UPDATE_TOKEN unset; public releases repos do not need an embedded GitHub PAT"
  fi
  local pubkey
  pubkey="$(read_pubkey)"
  if [[ -z "$pubkey" ]]; then
    echo "release local: catalog/release-pubkey.txt is empty. Run 'just release init-keys' first." >&2
    exit 1
  fi
  local key_file="${LOCKIN_RELEASE_SIGNING_KEY_FILE:-$DEFAULT_KEY_PATH}"
  if [[ -z "${LOCKIN_RELEASE_SIGNING_KEY:-}" && ! -r "$key_file" ]]; then
    echo "release local: Ed25519 signing key missing/unreadable ($key_file). Is Protect App From Overwrite ON?" >&2
    exit 1
  fi
  if [[ -n "${LOCKIN_KEYSTORE_PATH:-}" ]]; then
    local ks="${LOCKIN_KEYSTORE_PATH/#\~/$HOME}"
    if [[ ! -r "$ks" ]]; then
      echo "release local: Android release keystore is unreadable ($ks). Turn off Protect App From Overwrite first." >&2
      exit 1
    fi
  fi
  gh auth status >/dev/null

  # Preview & validate strictly greater version before modifying anything.
  local next_full
  next_full="$(python3 "$ROOT/scripts/release-version.py" "${VERSION_ARGS[@]}" --releases-repo "$repo" --dry-run)"
  local ver="${next_full%%+*}"
  local build="${next_full##*+}"
  local tag="v$ver"
  echo "==> release local: preparing $tag (build $build) for $repo"

  if [[ "${SKIP_CHECK:-}" != 1 ]]; then
    echo "==> release local: running just check"
    just check
  fi

  # A failed or killed check must leave the tree clean, or the next run
  # stops at require_clean_git before it can start.
  python3 "$ROOT/scripts/release-version.py" "${VERSION_ARGS[@]}" --releases-repo "$repo"

  local out_dir="$ROOT/dist/$tag"
  rm -rf "$out_dir"
  mkdir -p "$out_dir"

  echo "==> release local: building signed Android release APK"
  just app release
  local apk_out="$out_dir/lockin-android-$ver.apk"
  cp "$ROOT/app/apps/lockin/build/app/outputs/flutter-apk/app-prod-release.apk" "$apk_out"

  echo "==> release local: building signed Wear OS release APK"
  (cd "$ROOT/app/apps/lockin/android" && ./gradlew --console=plain :wear:assembleRelease)
  local wear_out="$out_dir/lockin-wear-$ver.apk"
  cp "$ROOT/app/apps/lockin/build/wear/outputs/apk/release/wear-release.apk" "$wear_out"

  echo "==> release local: building Arch Linux package"
  just linux pkg
  local pkg_src="$ROOT/target/lockin-v2-$ver-1-x86_64.pkg.tar.zst"
  if [[ ! -f "$pkg_src" ]]; then
    echo "release local: expected Arch package not found at $pkg_src" >&2
    exit 1
  fi
  local pkg_out="$out_dir/lockin-v2-$ver-1-x86_64.pkg.tar.zst"
  cp "$pkg_src" "$pkg_out"

  local notes="${NOTES:-Lock-In $tag}"
  local sign_args=()
  if [[ -n "${LOCKIN_RELEASE_SIGNING_KEY:-}" ]]; then
    sign_args=(--key-env LOCKIN_RELEASE_SIGNING_KEY)
  else
    sign_args=(--key-file "$key_file")
  fi

  echo "==> release local: generating & signing release.json"
  python3 "$ROOT/scripts/release-manifest.py" \
    --out-dir "$out_dir" \
    --version "$ver" \
    --version-code "$build" \
    --notes "$notes" \
    --android-apk "$apk_out" \
    --wear-apk "$wear_out" \
    --linux-arch "$pkg_out" \
    "${sign_args[@]}"

  if [[ "${NO_COMMIT:-}" != 1 ]]; then
    commit_and_tag "$ver"
    git push origin HEAD
    git push origin "$tag"
  fi

  local draft_flag=()
  if [[ "${DRAFT:-}" == 1 ]]; then
    draft_flag=(--draft)
  fi

  echo "==> release local: publishing $tag to $repo"
  gh release create "$tag" \
    --repo "$repo" \
    --title "Lock-In $tag" \
    --notes "$notes" \
    "${draft_flag[@]}" \
    "$apk_out" \
    "$wear_out" \
    "$pkg_out" \
    "$out_dir/release.json" \
    "$out_dir/release.json.sig" \
    "$out_dir/SHA256SUMS"

  echo "release local: published $tag to $repo"
}

cmd_cloud() {
  require_clean_git
  resolve_version_args

  local repo="${LOCKIN_UPDATE_REPO:-}"
  local pubkey
  pubkey="$(read_pubkey)"
  if [[ -z "$pubkey" ]]; then
    echo "release cloud: catalog/release-pubkey.txt is empty. Run 'just release init-keys' first." >&2
    exit 1
  fi
  gh auth status >/dev/null

  local next_full
  next_full="$(python3 "$ROOT/scripts/release-version.py" "${VERSION_ARGS[@]}" --releases-repo "$repo" --dry-run)"
  local ver="${next_full%%+*}"
  local build="${next_full##*+}"
  local tag="v$ver"
  echo "==> release cloud: bumping to $tag (build $build) and triggering GitHub Actions"

  python3 "$ROOT/scripts/release-version.py" "${VERSION_ARGS[@]}" --releases-repo "$repo"
  commit_and_tag "$ver"
  git push origin HEAD
  git push origin "$tag"

  if [[ "${DRAFT:-}" == 1 || -n "${NOTES:-}" ]]; then
    gh workflow run release.yml \
      -f "tag=$tag" \
      -f "draft=$([[ "${DRAFT:-}" == 1 ]] && echo true || echo false)" \
      -f "notes=${NOTES:-Lock-In $tag}"
  fi

  echo "release cloud: pushed $tag — monitor with: gh run list --workflow=release.yml"
}

case "$action" in
  init-keys) cmd_init_keys ;;
  bump) cmd_bump ;;
  local) cmd_local ;;
  cloud) cmd_cloud ;;
  *)
    echo "release: unknown action '$action' (expected init-keys, bump, local, or cloud)" >&2
    exit 1
    ;;
esac
