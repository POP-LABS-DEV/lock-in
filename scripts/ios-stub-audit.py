#!/usr/bin/env python3
"""Fail when production iPhone paths still use fail-closed stubs."""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def read(rel: str) -> str:
    return (ROOT / rel).read_text()


def fail(message: str) -> None:
    print(f"ios-stub-audit: {message}", file=sys.stderr)
    raise SystemExit(1)


def main() -> None:
    device_default = read("app/apps/lockin/lib/device/linux_device_api.dart")
    enforcer_default = read(
        "app/packages/lockin_enforcer/lib/src/linux/linux_enforcer_api.dart"
    )
    fail_device = read("app/apps/lockin/lib/device/fail_closed_device_api.dart")
    fail_enforcer = read(
        "app/packages/lockin_enforcer/lib/src/darwin/fail_closed_enforcer_api.dart"
    )
    plugin = read("app/packages/lockin_enforcer/ios/Classes/LockinEnforcerPlugin.swift")
    generator = read("scripts/ios-gen-enforcer-host.py")
    monitor = read(
        "app/apps/lockin/ios/DeviceActivityMonitor/DeviceActivityMonitorExtension.swift"
    )
    spm_plugin = read(
        "app/packages/lockin_enforcer/ios/lockin_enforcer/Sources/lockin_enforcer/LockinEnforcerPlugin.swift"
    )

    if "if (isIOSHost) return DeviceApi();" not in device_default:
        fail("production iOS DeviceApi is not the Pigeon client")
    if "if (isIOSHost) return EnforcerApi();" not in enforcer_default:
        fail("production iOS EnforcerApi is not the Pigeon client")
    if "IosDeviceApi" in fail_device or "IosDeviceApi" in device_default:
        fail("IosDeviceApi fail-closed stub is still present")
    if "IosEnforcerApi" in fail_enforcer or "IosEnforcerApi" in enforcer_default:
        fail("IosEnforcerApi fail-closed stub is still present")
    if "not connected yet" in fail_device or "not connected yet" in fail_enforcer:
        fail("fail-closed iPhone plugin copy is still present")
    if "DeviceHostIos()" not in plugin or "DeviceHostIos()" not in spm_plugin:
        fail("iOS plugin does not register DeviceHostIos")
    if "EnforcerHost()" not in plugin or "EnforcerHost()" not in spm_plugin:
        fail("iOS plugin does not register EnforcerHost")
    if '"hasBundledExtension"' in generator.split("UNSUPPORTED", 1)[1].split("}", 1)[0]:
        fail("hasBundledExtension is still marked unsupported")
    if '"refreshDriving"' in generator.split("UNSUPPORTED", 1)[1].split("}", 1)[0]:
        fail("refreshDriving is still marked unsupported")
    if '"currentSignals": "    return []"' in generator:
        fail("currentSignals still returns an empty list")
    if "screen-time" in monitor:
        fail("DeviceActivityMonitor still writes dummy screen-time usage")
    if "UsageStoreIos.noteThreshold" not in monitor:
        fail("DeviceActivityMonitor does not record Screen Time usage")
    print("ios-stub-audit: ok")


if __name__ == "__main__":
    main()
