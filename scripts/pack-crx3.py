#!/usr/bin/env python3
"""Packs an unpacked Chrome MV3 extension directory into a valid signed CRX3 archive.

Outputs:
  - <out>.crx         Valid CRX3 binary (Cr24 v3 protobuf header + RSA-SHA256 signature + ZIP)
  - <id-out>          Deterministic 32-character a..p Chromium extension ID
  - <version-out>     Version read from manifest.json (for updates.xml)

Uses only Python 3 stdlib and the `openssl` CLI (zero external Python packages).
"""

import argparse
import hashlib
import io
import json
import os
import struct
import subprocess
import tempfile
import zipfile
from pathlib import Path


def encode_varint(value: int) -> bytes:
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def encode_len_field(field_number: int, data: bytes) -> bytes:
    tag = (field_number << 3) | 2  # wire type 2 = length-delimited
    return encode_varint(tag) + encode_varint(len(data)) + data


def ensure_rsa_key(key_path: Path) -> None:
    if key_path.exists():
        return
    key_path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            "openssl",
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
            "-out",
            str(key_path),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    os.chmod(key_path, 0o600)


def public_key_der(key_path: Path) -> bytes:
    return subprocess.check_output(
        ["openssl", "pkey", "-in", str(key_path), "-pubout", "-outform", "DER"],
        stderr=subprocess.DEVNULL,
    )


def crx_id_from_pub_der(pub_der: bytes) -> tuple[bytes, str]:
    raw_id = hashlib.sha256(pub_der).digest()[:16]
    chars = []
    for b in raw_id:
        chars.append(chr(ord("a") + (b >> 4)))
        chars.append(chr(ord("a") + (b & 0x0F)))
    return raw_id, "".join(chars)


def zip_directory(src_dir: Path) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for path in sorted(src_dir.rglob("*")):
            if path.is_file():
                rel = path.relative_to(src_dir).as_posix()
                info = zipfile.ZipInfo(rel, date_time=(2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                zf.writestr(info, path.read_bytes())
    return buf.getvalue()


def rsa_sha256_sign(key_path: Path, payload: bytes) -> bytes:
    with tempfile.NamedTemporaryFile(delete=False) as tmp:
        tmp.write(payload)
        tmp_path = tmp.name
    try:
        return subprocess.check_output(
            ["openssl", "dgst", "-sha256", "-sign", str(key_path), tmp_path],
            stderr=subprocess.DEVNULL,
        )
    finally:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass


def build_crx3(src_dir: Path, key_path: Path) -> tuple[bytes, str, str]:
    manifest_path = src_dir / "manifest.json"
    if not manifest_path.is_file():
        raise FileNotFoundError(f"missing manifest.json in {src_dir}")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    version = str(manifest.get("version", "0.1.0")).strip() or "0.1.0"

    ensure_rsa_key(key_path)
    pub_der = public_key_der(key_path)
    raw_id, ext_id = crx_id_from_pub_der(pub_der)
    zip_bytes = zip_directory(src_dir)

    # SignedData { bytes crx_id = 1; }
    signed_header_data = encode_len_field(1, raw_id)
    # Signing input per CRX3 spec: "CRX3 SignedData\x00" || u32_le(len(signed_header_data)) || signed_header_data || zip
    to_sign = (
        b"CRX3 SignedData\x00"
        + struct.pack("<I", len(signed_header_data))
        + signed_header_data
        + zip_bytes
    )
    signature = rsa_sha256_sign(key_path, to_sign)

    # AsymmetricKeyProof { bytes public_key = 1; bytes signature = 2; }
    proof = encode_len_field(1, pub_der) + encode_len_field(2, signature)
    # CrxFileHeader { repeated AsymmetricKeyProof sha256_with_rsa = 2; bytes signed_header_data = 10000; }
    header = encode_len_field(2, proof) + encode_len_field(10000, signed_header_data)

    crx = b"Cr24" + struct.pack("<II", 3, len(header)) + header + zip_bytes
    return crx, ext_id, version


def main() -> None:
    parser = argparse.ArgumentParser(description="Pack an unpacked MV3 extension into CRX3.")
    parser.add_argument("--dir", required=True, help="Unpacked Chrome MV3 build directory")
    parser.add_argument("--key", required=True, help="Path to RSA-2048 PEM key (created if absent)")
    parser.add_argument("--out", required=True, help="Output .crx path")
    parser.add_argument("--id-out", help="Optional output file for 32-char extension ID")
    parser.add_argument("--version-out", help="Optional output file for manifest version")
    args = parser.parse_args()

    crx, ext_id, version = build_crx3(Path(args.dir), Path(args.key))
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(crx)
    if args.id_out:
        Path(args.id_out).write_text(ext_id + "\n", encoding="utf-8")
    if args.version_out:
        Path(args.version_out).write_text(version + "\n", encoding="utf-8")
    print(f"Packed CRX3 id={ext_id} version={version} bytes={len(crx)} -> {out_path}")


if __name__ == "__main__":
    main()
