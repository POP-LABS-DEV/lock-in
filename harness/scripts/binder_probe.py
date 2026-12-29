"""Read-only sampler for a single running harness workload, never the production app.

Run separately alongside repeated dns-allow, screen-clean, app-block, or service
reconnect cycles on the *same* emulator process. The phase labels the external
workload; this probe does not inject rules, change network settings or drive UI.
Example: python3 harness/scripts/binder_probe.py emulator-5554 capture --allow-growth 8
"""

import argparse
import json
import re
import statistics
import subprocess
import time

PACKAGE = "dev.lockin.v2"
COUNTERS = ("Local Binders", "Proxy Binders", "Death Recipients")


def parse_meminfo(text):
    header = re.search(r"\*\* MEMINFO in pid (\d+) \[([^]]+)] \*\*", text)
    if not header or header[2] != PACKAGE:
        raise ValueError("Expected the main harness process")
    body = text[header.end():].split("** MEMINFO", 1)[0]
    values = {}
    for counter in COUNTERS:
        match = re.search(rf"{counter}\s*:\s*(\d+)", body)
        if not match:
            raise ValueError(f"No {counter} in harness meminfo")
        values[counter] = int(match[1])
    return int(header[1]), values


def growth(samples):
    """Compare medians in disjoint early and late windows, ignoring isolated spikes."""
    width = len(samples) // 3
    if width < 3:
        raise ValueError("Need at least nine post-warmup samples")
    return {
        name: statistics.median(row[name] for row in samples[-width:])
        - statistics.median(row[name] for row in samples[:width])
        for name in COUNTERS
    }


def probe(serial, phase, count, interval, allowance):
    if not re.fullmatch(r"emulator-\d+", serial):
        raise ValueError("An explicit Android emulator serial is required")

    def shell(*args):
        return subprocess.check_output(
            ["adb", "-s", serial, "shell", *args], text=True, timeout=15
        )

    if shell("getprop", "ro.kernel.qemu").strip() != "1":
        raise ValueError("Not a QEMU emulator")
    samples = []
    pid = None
    for index in range(-3, count):
        current, values = parse_meminfo(shell("dumpsys", "meminfo", PACKAGE))
        if pid is not None and pid != current:
            raise ValueError("Process restarted; cannot infer a plateau across PIDs")
        pid = current
        print(json.dumps(dict(phase=phase, pid=pid, sample=index, **values)), flush=True)
        if index >= 0:
            samples.append(values)
        if index + 1 < count:
            time.sleep(interval)
    delta = growth(samples)
    print(json.dumps(dict(phase=phase, median_growth=delta, allowance=allowance)))
    return int(any(value > allowance for value in delta.values()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("serial")
    parser.add_argument("phase", choices=("dns", "capture", "overlay", "reconnect"))
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--interval", type=float, default=2)
    parser.add_argument("--allow-growth", type=int, required=True)
    options = parser.parse_args()
    if options.samples < 9 or options.interval <= 0 or options.allow_growth < 0:
        parser.error("Need >=9 samples, a positive interval and nonnegative allowance")
    raise SystemExit(probe(options.serial, options.phase, options.samples,
                           options.interval, options.allow_growth))
