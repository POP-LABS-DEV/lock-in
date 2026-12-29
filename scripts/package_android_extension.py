#!/usr/bin/env python3
"""Validate and install the Mozilla-signed Firefox extension in Android assets."""

import json
import shutil
import sys
import zipfile
from pathlib import Path


def main() -> int:
    if len(sys.argv) != 4:
        raise SystemExit("usage: package_android_extension.py SIGNED_XPI ASSET_XPI VERSION")
    source = Path(sys.argv[1])
    destination = Path(sys.argv[2])
    expected_version = sys.argv[3]
    if not source.is_file():
        raise SystemExit(f"Signed XPI not found: {source}")

    try:
        with zipfile.ZipFile(source) as archive:
            required = {"manifest.json", "META-INF/mozilla.rsa", "META-INF/mozilla.sf"}
            missing = required.difference(archive.namelist())
            if missing:
                raise SystemExit(f"XPI is not Mozilla-signed or has no manifest: {', '.join(sorted(missing))}")
            manifest = json.loads(archive.read("manifest.json"))
    except (OSError, zipfile.BadZipFile, json.JSONDecodeError) as error:
        raise SystemExit(f"Could not read signed XPI {source}: {error}") from error

    gecko = manifest.get("browser_specific_settings", {}).get("gecko", {})
    addon_id = gecko.get("id")
    version = manifest.get("version")
    if addon_id != "lockin@lockin.dev" or version != expected_version:
        raise SystemExit(
            f"Expected lockin@lockin.dev version {expected_version}; found {addon_id} version {version}"
        )

    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    print(f"Installed Mozilla-signed Firefox {version} XPI: {destination}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
