#!/usr/bin/env python3
"""Canonical monorepo version manager for Lock-In v2.

Synchronizes:
  - VERSION (X.Y.Z+N)
  - app/apps/lockin/pubspec.yaml (version: X.Y.Z+N)
  - crates/lockin-linux/packaging/PKGBUILD (pkgver=X.Y.Z, pkgrel=1)
  - Cargo.toml ([workspace.package] version = "X.Y.Z")
  - app/apps/lockin/android/wear/build.gradle.kts (versionCode = N, versionName = "X.Y.Z")

Deliberately leaves extensions/package.json untouched because Gradle's
copyFirefoxXpi validates it against the Mozilla-signed lockin-firefox.xpi.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from typing import Optional, Tuple

SEMVER_RE = re.compile(r"^v?(\d+)\.(\d+)\.(\d+)(?:\+(\d+))?$")


def parse_version(raw: str) -> Tuple[int, int, int, Optional[int]]:
    m = SEMVER_RE.match(raw.strip())
    if not m:
        raise ValueError(f"invalid version '{raw}' (expected X.Y.Z or X.Y.Z+N)")
    major, minor, patch = int(m.group(1)), int(m.group(2)), int(m.group(3))
    build = int(m.group(4)) if m.group(4) is not None else None
    return major, minor, patch, build


def semver_tuple(raw: str) -> Tuple[int, int, int]:
    maj, min_, pat, _ = parse_version(raw)
    return (maj, min_, pat)


def format_semver(v: Tuple[int, int, int]) -> str:
    return f"{v[0]}.{v[1]}.{v[2]}"


def bump_semver(current: Tuple[int, int, int], kind: str) -> Tuple[int, int, int]:
    maj, min_, pat = current
    if kind == "patch":
        return (maj, min_, pat + 1)
    if kind == "minor":
        return (maj, min_ + 1, 0)
    if kind == "major":
        return (maj + 1, 0, 0)
    raise ValueError(f"unknown bump kind '{kind}' (use patch, minor, or major)")


def read_canonical_version(root: Path) -> Tuple[Tuple[int, int, int], int]:
    text = (root / "VERSION").read_text(encoding="utf-8").strip()
    maj, min_, pat, build = parse_version(text)
    if build is None or build < 1:
        raise ValueError(f"VERSION must include +<buildNumber>, got '{text}'")
    return (maj, min_, pat), build


def latest_git_semver_tag(root: Path) -> Optional[Tuple[int, int, int]]:
    proc = subprocess.run(
        ["git", "-C", str(root), "tag", "--list", "v*.*.*"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    best: Optional[Tuple[int, int, int]] = None
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            ver = semver_tuple(line)
        except ValueError:
            continue
        if best is None or ver > best:
            best = ver
    return best


def git_tag_exists(root: Path, tag: str) -> bool:
    proc = subprocess.run(
        ["git", "-C", str(root), "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"],
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.returncode == 0


def latest_github_release_tag(repo: str) -> Optional[Tuple[int, int, int]]:
    if not repo:
        return None
    proc = subprocess.run(
        ["gh", "release", "list", "--repo", repo, "--limit", "20", "--json", "tagName"],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    try:
        items = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    best: Optional[Tuple[int, int, int]] = None
    for item in items:
        tag = str(item.get("tagName", "")).strip()
        try:
            ver = semver_tuple(tag)
        except ValueError:
            continue
        if best is None or ver > best:
            best = ver
    return best


def replace_once(path: Path, pattern: str, replacement: str, *, flags: int = 0) -> None:
    text = path.read_text(encoding="utf-8")
    new_text, count = re.subn(pattern, replacement, text, count=1, flags=flags)
    if count != 1:
        raise RuntimeError(f"expected 1 match for {pattern!r} in {path}, got {count}")
    path.write_text(new_text, encoding="utf-8")


def replace_workspace_cargo_version(cargo_toml: Path, ver_str: str) -> None:
    text = cargo_toml.read_text(encoding="utf-8")
    pattern = r"(\[workspace\.package\][^\[]*?^version\s*=\s*\")([^\"]+)(\")"
    new_text, count = re.subn(
        pattern,
        rf"\g<1>{ver_str}\g<3>",
        text,
        count=1,
        flags=re.MULTILINE | re.DOTALL,
    )
    if count != 1:
        raise RuntimeError(f"could not find [workspace.package] version in {cargo_toml}")
    cargo_toml.write_text(new_text, encoding="utf-8")


def workspace_member_names(root: Path) -> set[str]:
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    names: set[str] = set()
    for member in manifest["workspace"]["members"]:
        member_manifest = tomllib.loads((root / member / "Cargo.toml").read_text(encoding="utf-8"))
        names.add(member_manifest["package"]["name"])
    return names


def rewrite_workspace_lock(text: str, names: set[str], ver_str: str) -> str:
    """Set each workspace package's lockfile version.

    This machine has no local crates.io index, so `cargo update --offline`
    cannot resolve crates such as prost. A workspace version bump does not
    change those dependencies. Registry packages keep their versions.
    """
    marker = "[[package]]\n"
    start = text.find(marker)
    if start < 0:
        raise RuntimeError("Cargo.lock has no packages")
    preamble, body = text[:start], text[start:]
    blocks = re.split(r"(?m)^(?=\[\[package\]\]\n)", body)
    found: set[str] = set()
    rewritten: list[str] = []
    for block in blocks:
        if not block.startswith(marker):
            rewritten.append(block)
            continue
        lines = block.splitlines(keepends=True)
        name: Optional[str] = None
        has_source = False
        version_at: Optional[int] = None
        for index, line in enumerate(lines):
            if line.startswith("dependencies = ") or line.startswith("["):
                if index > 0:
                    break
            if line.startswith('name = "'):
                name = line.split('"', 2)[1]
            elif line.startswith("source = "):
                has_source = True
            elif line.startswith("version = ") and version_at is None:
                version_at = index
        if name in names and not has_source:
            if version_at is None:
                raise RuntimeError(f"Cargo.lock entry for {name} has no version")
            lines[version_at] = f'version = "{ver_str}"\n'
            found.add(name)
        rewritten.append("".join(lines))
    missing = names - found
    if missing:
        raise RuntimeError("Cargo.lock is missing workspace packages: " + ", ".join(sorted(missing)))
    return preamble + "".join(rewritten)


def sync_workspace_lock(root: Path, ver_str: str) -> None:
    lock_path = root / "Cargo.lock"
    if not lock_path.is_file():
        return
    original = lock_path.read_text(encoding="utf-8")
    updated = rewrite_workspace_lock(original, workspace_member_names(root), ver_str)
    if updated != original:
        lock_path.write_text(updated, encoding="utf-8")


def write_all_versions(root: Path, ver: Tuple[int, int, int], build: int, *, sync_cargo_lock: bool = True) -> None:
    ver_str = format_semver(ver)
    full = f"{ver_str}+{build}"

    (root / "VERSION").write_text(f"{full}\n", encoding="utf-8")

    replace_once(
        root / "app/apps/lockin/pubspec.yaml",
        r"^version:\s*.+$",
        f"version: {full}",
        flags=re.MULTILINE,
    )

    replace_once(
        root / "crates/lockin-linux/packaging/PKGBUILD",
        r"^pkgver=.+$",
        f"pkgver={ver_str}",
        flags=re.MULTILINE,
    )
    replace_once(
        root / "crates/lockin-linux/packaging/PKGBUILD",
        r"^pkgrel=.+$",
        "pkgrel=1",
        flags=re.MULTILINE,
    )

    replace_workspace_cargo_version(root / "Cargo.toml", ver_str)

    wear_gradle = root / "app/apps/lockin/android/wear/build.gradle.kts"
    replace_once(
        wear_gradle,
        r"^(\s*versionCode\s*=\s*)\d+",
        rf"\g<1>{build}",
        flags=re.MULTILINE,
    )
    replace_once(
        wear_gradle,
        r'^(\s*versionName\s*=\s*)"[^"]+"',
        rf'\g<1>"{ver_str}"',
        flags=re.MULTILINE,
    )

    if sync_cargo_lock:
        sync_workspace_lock(root, ver_str)


def verify_versions_in_sync(root: Path, expected_tag: Optional[str] = None) -> Tuple[str, int]:
    ver, build = read_canonical_version(root)
    ver_str = format_semver(ver)
    full = f"{ver_str}+{build}"

    errors: list[str] = []
    if expected_tag is not None:
        tag_ver = semver_tuple(expected_tag)
        if tag_ver != ver:
            errors.append(f"tag {expected_tag} does not match VERSION {ver_str}")

    pubspec = (root / "app/apps/lockin/pubspec.yaml").read_text(encoding="utf-8")
    if not re.search(rf"^version:\s*{re.escape(full)}\s*$", pubspec, flags=re.MULTILINE):
        errors.append(f"app/apps/lockin/pubspec.yaml does not match {full}")

    pkgbuild = (root / "crates/lockin-linux/packaging/PKGBUILD").read_text(encoding="utf-8")
    if not re.search(rf"^pkgver={re.escape(ver_str)}\s*$", pkgbuild, flags=re.MULTILINE):
        errors.append(f"PKGBUILD pkgver does not match {ver_str}")

    cargo = (root / "Cargo.toml").read_text(encoding="utf-8")
    if not re.search(
        rf"\[workspace\.package\][^\[]*?^version\s*=\s*\"{re.escape(ver_str)}\"",
        cargo,
        flags=re.MULTILINE | re.DOTALL,
    ):
        errors.append(f"Cargo.toml [workspace.package] version does not match {ver_str}")

    wear = (root / "app/apps/lockin/android/wear/build.gradle.kts").read_text(encoding="utf-8")
    if not re.search(rf"^\s*versionCode\s*=\s*{build}\s*$", wear, flags=re.MULTILINE):
        errors.append(f"wear/build.gradle.kts versionCode does not match {build}")
    if not re.search(rf'^\s*versionName\s*=\s*"{re.escape(ver_str)}"\s*$', wear, flags=re.MULTILINE):
        errors.append(f"wear/build.gradle.kts versionName does not match {ver_str}")

    if errors:
        raise RuntimeError("version sync check failed:\n  - " + "\n  - ".join(errors))
    return ver_str, build


def compute_next_version(
    root: Path,
    *,
    explicit_version: Optional[str],
    bump: Optional[str],
    releases_repo: Optional[str],
    check_remote: bool,
) -> Tuple[Tuple[int, int, int], int]:
    current_ver, current_build = read_canonical_version(root)
    git_latest = latest_git_semver_tag(root)
    gh_latest = latest_github_release_tag(releases_repo or "") if check_remote else None

    floor = current_ver
    floor_source = f"VERSION ({format_semver(current_ver)})"
    if git_latest is not None and git_latest > floor:
        floor = git_latest
        floor_source = f"git tag v{format_semver(git_latest)}"
    if gh_latest is not None and gh_latest > floor:
        floor = gh_latest
        floor_source = f"GitHub release v{format_semver(gh_latest)}"

    if explicit_version and bump:
        raise ValueError("specify either --version or --bump, not both")
    if explicit_version:
        maj, min_, pat, explicit_build = parse_version(explicit_version)
        target = (maj, min_, pat)
        next_build = explicit_build if explicit_build is not None else current_build + 1
    elif bump:
        target = bump_semver(floor, bump)
        next_build = current_build + 1
    else:
        raise ValueError("must provide --version X.Y.Z or --bump patch|minor|major")

    if target <= floor:
        raise ValueError(
            f"new version {format_semver(target)} must be strictly greater than {floor_source}"
        )
    if next_build <= current_build:
        raise ValueError(
            f"new build number {next_build} must be strictly greater than current {current_build}"
        )
    tag = f"v{format_semver(target)}"
    if git_tag_exists(root, tag):
        raise ValueError(f"git tag {tag} already exists")
    return target, next_build


def self_test() -> None:
    sample = """# lock
version = 4

[[package]]
name = "ascii"
version = "1.1.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "lockin-proto"
version = "1.1.0"
dependencies = [
 "prost",
]
"""
    rewritten = rewrite_workspace_lock(sample, {"lockin-proto"}, "1.1.1")
    if 'name = "ascii"\nversion = "1.1.0"\n' not in rewritten:
        raise AssertionError("registry package version changed")
    if 'name = "lockin-proto"\nversion = "1.1.1"\n' not in rewritten:
        raise AssertionError("workspace package version was not updated")
    if "prost" not in rewritten:
        raise AssertionError("dependency list was dropped")

    with tempfile.TemporaryDirectory(prefix="lockin-version-test-") as td:
        root = Path(td)
        (root / "VERSION").write_text("2.0.0+4\n", encoding="utf-8")
        (root / "app/apps/lockin").mkdir(parents=True)
        (root / "app/apps/lockin/pubspec.yaml").write_text(
            "name: lockin\nversion: 2.0.0+4\n", encoding="utf-8"
        )
        (root / "crates/lockin-linux/packaging").mkdir(parents=True)
        (root / "crates/lockin-linux/packaging/PKGBUILD").write_text(
            "pkgname=lockin-v2\npkgver=2.0.0\npkgrel=2\n", encoding="utf-8"
        )
        (root / "Cargo.toml").write_text(
            '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "2.0.0"\nedition = "2024"\n',
            encoding="utf-8",
        )
        (root / "app/apps/lockin/android/wear").mkdir(parents=True)
        (root / "app/apps/lockin/android/wear/build.gradle.kts").write_text(
            'defaultConfig {\n    versionCode = 4\n    versionName = "2.0.0"\n}\n',
            encoding="utf-8",
        )
        (root / "extensions").mkdir(parents=True)
        ext_pkg = root / "extensions/package.json"
        ext_pkg.write_text('{"version": "0.3.10"}\n', encoding="utf-8")

        subprocess.run(["git", "-C", str(root), "init", "-q"], check=True)
        subprocess.run(["git", "-C", str(root), "config", "user.email", "t@t"], check=True)
        subprocess.run(["git", "-C", str(root), "config", "user.name", "t"], check=True)
        subprocess.run(["git", "-C", str(root), "add", "."], check=True)
        subprocess.run(["git", "-C", str(root), "commit", "-q", "-m", "init"], check=True)
        subprocess.run(["git", "-C", str(root), "tag", "v2.0.0"], check=True)

        assert verify_versions_in_sync(root, expected_tag="v2.0.0") == ("2.0.0", 4)

        # Reject equal or older version.
        for bad in ("2.0.0", "1.9.9"):
            try:
                compute_next_version(
                    root, explicit_version=bad, bump=None, releases_repo=None, check_remote=False
                )
                raise AssertionError(f"should reject {bad}")
            except ValueError:
                pass

        # Bump patch -> 2.0.1+5.
        nxt, bld = compute_next_version(
            root, explicit_version=None, bump="patch", releases_repo=None, check_remote=False
        )
        assert (nxt, bld) == ((2, 0, 1), 5)
        write_all_versions(root, nxt, bld, sync_cargo_lock=False)
        assert verify_versions_in_sync(root, expected_tag="v2.0.1") == ("2.0.1", 5)
        assert "pkgrel=1" in (root / "crates/lockin-linux/packaging/PKGBUILD").read_text()
        assert ext_pkg.read_text() == '{"version": "0.3.10"}\n'

        # Bump minor -> 2.1.0+6.
        nxt2, bld2 = compute_next_version(
            root, explicit_version=None, bump="minor", releases_repo=None, check_remote=False
        )
        assert (nxt2, bld2) == ((2, 1, 0), 6)
        write_all_versions(root, nxt2, bld2, sync_cargo_lock=False)
        assert verify_versions_in_sync(root, expected_tag="v2.1.0") == ("2.1.0", 6)

    print("release-version.py self-test ok")


def main() -> int:
    parser = argparse.ArgumentParser(description="Lock-In v2 canonical version manager")
    parser.add_argument("--root", default=str(Path(__file__).resolve().parent.parent))
    parser.add_argument("--version", dest="explicit_version")
    parser.add_argument("--bump", choices=["patch", "minor", "major"])
    parser.add_argument("--releases-repo", default=os.environ.get("LOCKIN_UPDATE_REPO", ""))
    parser.add_argument("--no-remote-check", action="store_true")
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--check", action="store_true", help="Verify all files match VERSION")
    parser.add_argument("--expect-tag", help="With --check, assert tag matches VERSION")
    parser.add_argument("--print-current", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()

    if args.self_test:
        self_test()
        return 0

    root = Path(args.root).resolve()
    if args.print_current:
        ver, build = read_canonical_version(root)
        print(f"{format_semver(ver)}+{build}")
        return 0

    if args.check:
        ver_str, build = verify_versions_in_sync(root, expected_tag=args.expect_tag)
        print(f"version check ok: {ver_str}+{build}")
        return 0

    target, next_build = compute_next_version(
        root,
        explicit_version=args.explicit_version,
        bump=args.bump,
        releases_repo=args.releases_repo,
        check_remote=not args.no_remote_check,
    )
    ver_str = format_semver(target)
    if args.dry_run:
        print(f"{ver_str}+{next_build}")
        return 0

    write_all_versions(root, target, next_build)
    verify_versions_in_sync(root)
    print(f"{ver_str}+{next_build}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:
        print(f"release-version: {exc}", file=sys.stderr)
        raise SystemExit(1)
