#!/usr/bin/env python3
"""Generates release.json, SHA256SUMS, and Ed25519 release.json.sig for Lock-In releases."""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Dict, Optional


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def build_manifest(
    *,
    version: str,
    version_code: int,
    notes: str,
    android_apk: Optional[Path],
    wear_apk: Optional[Path],
    linux_arch: Optional[Path],
    linux_deb: Optional[Path] = None,
    linux_rpm: Optional[Path] = None,
) -> Dict[str, object]:
    assets: Dict[str, Dict[str, object]] = {}
    for key, p in [
        ("android_apk", android_apk),
        ("wear_apk", wear_apk),
        ("linux_arch_x86_64", linux_arch),
        ("linux_deb_x86_64", linux_deb),
        ("linux_rpm_x86_64", linux_rpm),
    ]:
        if p is None:
            continue
        if not p.is_file():
            raise FileNotFoundError(f"missing release asset {key}: {p}")
        assets[key] = {
            "name": p.name,
            "sha256": sha256_file(p),
            "size": p.stat().st_size,
        }
    if not assets:
        raise ValueError("at least one release asset is required")
    return {
        "schema": 1,
        "version": version,
        "versionCode": version_code,
        "tag": f"v{version}",
        "publishedAt": dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "notes": notes,
        "assets": assets,
    }


def write_sha256sums(out_dir: Path, manifest: Dict[str, object]) -> Path:
    lines = []
    assets = manifest["assets"]
    assert isinstance(assets, dict)
    for info in assets.values():
        lines.append(f"{info['sha256']}  {info['name']}")
    manifest_path = out_dir / "release.json"
    lines.append(f"{sha256_file(manifest_path)}  release.json")
    sums_path = out_dir / "SHA256SUMS"
    sums_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return sums_path


def sign_and_verify(
    *,
    root: Path,
    manifest_path: Path,
    sig_path: Path,
    key_file: Optional[str],
    key_env: Optional[str],
    pubkey_file: Path,
    signer_bin: Optional[str],
) -> None:
    if signer_bin:
        cmd_prefix = [signer_bin]
    else:
        cmd_prefix = [
            "cargo",
            "run",
            "-q",
            "-p",
            "lockin-crypto",
            "--bin",
            "lockin-release-sign",
            "--",
        ]

    sign_cmd = cmd_prefix + ["sign", "--in", str(manifest_path), "--out", str(sig_path)]
    if key_file:
        sign_cmd += ["--key", key_file]
    elif key_env:
        sign_cmd += ["--key-env", key_env]
    else:
        raise ValueError("signing requires --key-file or --key-env")

    subprocess.run(sign_cmd, cwd=str(root), check=True)

    verify_cmd = cmd_prefix + [
        "verify",
        "--pubkey-file",
        str(pubkey_file),
        "--in",
        str(manifest_path),
        "--sig",
        str(sig_path),
    ]
    subprocess.run(verify_cmd, cwd=str(root), check=True)


def self_test(root: Path) -> None:
    with tempfile.TemporaryDirectory(prefix="lockin-manifest-test-") as td:
        tmp = Path(td)
        apk = tmp / "lockin-android-2.0.1.apk"
        apk.write_bytes(b"fake-apk-bytes")
        pkg = tmp / "lockin-v2-2.0.1-1-x86_64.pkg.tar.zst"
        pkg.write_bytes(b"fake-pkg-bytes")
        deb = tmp / "lockin-v2_2.0.1_amd64.deb"
        deb.write_bytes(b"fake-deb-bytes")
        rpm = tmp / "lockin-v2-2.0.1-1.x86_64.rpm"
        rpm.write_bytes(b"fake-rpm-bytes")
        key_file = tmp / "ed25519.key"
        pub_file = tmp / "pubkey.txt"

        subprocess.run(
            [
                "cargo",
                "run",
                "-q",
                "-p",
                "lockin-crypto",
                "--bin",
                "lockin-release-sign",
                "--",
                "keygen",
                "--out",
                str(key_file),
                "--pubkey-out",
                str(pub_file),
            ],
            cwd=str(root),
            check=True,
            capture_output=True,
        )

        manifest = build_manifest(
            version="2.0.1",
            version_code=5,
            notes="Test release",
            android_apk=apk,
            wear_apk=None,
            linux_arch=pkg,
            linux_deb=deb,
            linux_rpm=rpm,
        )
        manifest_path = tmp / "release.json"
        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        sums = write_sha256sums(tmp, manifest)
        assert "lockin-android-2.0.1.apk" in sums.read_text(encoding="utf-8")
        assert "lockin-v2-2.0.1-1-x86_64.pkg.tar.zst" in sums.read_text(encoding="utf-8")
        assert "lockin-v2_2.0.1_amd64.deb" in sums.read_text(encoding="utf-8")
        assert "lockin-v2-2.0.1-1.x86_64.rpm" in sums.read_text(encoding="utf-8")
        assets = manifest["assets"]
        assert isinstance(assets, dict)
        assert "linux_deb_x86_64" in assets
        assert "linux_rpm_x86_64" in assets

        sig_path = tmp / "release.json.sig"
        sign_and_verify(
            root=root,
            manifest_path=manifest_path,
            sig_path=sig_path,
            key_file=str(key_file),
            key_env=None,
            pubkey_file=pub_file,
            signer_bin=None,
        )
        assert len(sig_path.read_text(encoding="utf-8").strip()) == 128

    print("release-manifest.py self-test ok")


def main() -> int:
    parser = argparse.ArgumentParser(description="Build & sign Lock-In release.json manifest")
    parser.add_argument("--root", default=str(Path(__file__).resolve().parent.parent))
    parser.add_argument("--out-dir")
    parser.add_argument("--version")
    parser.add_argument("--version-code", type=int)
    parser.add_argument("--notes", default="")
    parser.add_argument("--android-apk")
    parser.add_argument("--wear-apk")
    parser.add_argument("--linux-arch")
    parser.add_argument("--linux-deb")
    parser.add_argument("--linux-rpm")
    parser.add_argument("--key-file")
    parser.add_argument("--key-env")
    parser.add_argument("--pubkey-file")
    parser.add_argument("--signer-bin")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()

    root = Path(args.root).resolve()
    if args.self_test:
        self_test(root)
        return 0

    if not args.out_dir or not args.version or args.version_code is None:
        parser.error("--out-dir, --version, and --version-code are required")

    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    manifest = build_manifest(
        version=args.version,
        version_code=args.version_code,
        notes=args.notes,
        android_apk=Path(args.android_apk) if args.android_apk else None,
        wear_apk=Path(args.wear_apk) if args.wear_apk else None,
        linux_arch=Path(args.linux_arch) if args.linux_arch else None,
        linux_deb=Path(args.linux_deb) if args.linux_deb else None,
        linux_rpm=Path(args.linux_rpm) if args.linux_rpm else None,
    )
    manifest_path = out_dir / "release.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    write_sha256sums(out_dir, manifest)

    pubkey_file = Path(args.pubkey_file) if args.pubkey_file else root / "catalog/release-pubkey.txt"
    sig_path = out_dir / "release.json.sig"
    sign_and_verify(
        root=root,
        manifest_path=manifest_path,
        sig_path=sig_path,
        key_file=args.key_file,
        key_env=args.key_env,
        pubkey_file=pubkey_file,
        signer_bin=args.signer_bin,
    )
    print(f"release-manifest: signed {manifest_path} -> {sig_path}")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:
        print(f"release-manifest: {exc}", file=sys.stderr)
        raise SystemExit(1)
