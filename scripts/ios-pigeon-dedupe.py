#!/usr/bin/env python3
"""Keep EnforcerApi and DeviceApi Pigeon Swift files in one plugin module."""

from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEVICE = ROOT / "app/packages/lockin_enforcer/ios/Classes/DeviceApi.g.swift"

REPLACEMENTS = {
    "PigeonError": "DevicePigeonError",
    "createConnectionError": "deviceCreateConnectionError",
    "nilOrValue": "deviceNilOrValue",
    "wrapError": "deviceWrapError",
    "wrapResult": "deviceWrapResult",
}


def main() -> None:
    if not DEVICE.exists():
        return
    text = DEVICE.read_text()
    if "DevicePigeonError" in text and "final class PigeonError" not in text:
        print(f"already deduped {DEVICE}")
        return
    for old, new in REPLACEMENTS.items():
        text = text.replace(old, new)
    DEVICE.write_text(text)
    print(f"deduped {DEVICE}")


if __name__ == "__main__":
    main()
