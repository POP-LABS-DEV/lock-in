#!/usr/bin/env python3
"""Lock-In v2 size and coverage report.

Counts source files and code lines (blanks and comments removed) and reads
coverage files written by the test recipes. Does not run tests.
"""

from __future__ import annotations

import json
import re
import sys
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SKIP_DIRS = {
    ".dart_tool",
    ".git",
    ".gradle",
    ".harness-runs",
    ".idea",
    ".output",
    ".plugin_symlinks",
    ".signed",
    "ephemeral",
    ".uniffi-stash",
    ".vision-models",
    ".wxt",
    "__pycache__",
    "build",
    "coverage",
    "gen",
    "jniLibs",
    "node_modules",
    "target",
}

# kind -> comment family. "slash" is // and /* */. "hash" is #.
LANG = {
    ".rs": ("Rust", "slash", "rs"),
    ".dart": ("Dart", "slash", "dart"),
    ".kt": ("Kotlin", "slash", "kt"),
    ".kts": ("Kotlin", "slash", "kt"),
    ".java": ("Java", "slash", "java"),
    ".ts": ("TypeScript", "slash", "ts"),
    ".tsx": ("TypeScript", "slash", "ts"),
    ".js": ("JavaScript", "slash", "ts"),
    ".mjs": ("JavaScript", "slash", "ts"),
    ".c": ("C", "slash", "c"),
    ".h": ("C", "slash", "c"),
    ".cc": ("C++", "slash", "c"),
    ".cpp": ("C++", "slash", "c"),
    ".hpp": ("C++", "slash", "c"),
    ".proto": ("Protobuf", "slash", "proto"),
    ".py": ("Python", "hash", "py"),
    ".sh": ("Shell", "hash", "sh"),
}

AREAS = (
    "proto",
    "crates",
    "server",
    "app",
    "extensions",
    "harness",
    "catalog",
    "scripts",
)

TEST_RE = {
    "rs": re.compile(r"#\[(?:tokio::)?test\b"),
    "dart": re.compile(r"\b(?:testWidgets|goldenTest|test)\s*\("),
    "kt": re.compile(r"@(?:ParameterizedTest|Test)\b"),
    # `.test(` is a method call (RegExp). Vitest tests are `it(` / `test(`.
    "ts": re.compile(r"(?<!\.)\b(?:it|test)\s*\("),
}

# Reports the test recipes write. The command that produces each one.
EXPECTED = (
    ("rust core", "target/coverage/core.lcov", "just core test"),
    ("rust crypto", "target/coverage/crypto.lcov", "just api test"),
    ("rust api", "target/coverage/api.lcov", "just api test"),
    ("rust linux", "target/coverage/linux.lcov", "just linux test"),
    ("dart dashboard", "app/apps/dashboard/coverage/lcov.info", "just dashboard test"),
    ("dart gallery", "app/apps/gallery/coverage/lcov.info", "just app test"),
    ("dart lockin", "app/apps/lockin/coverage/lcov.info", "just app test"),
    ("dart lockin_enforcer", "app/packages/lockin_enforcer/coverage/lcov.info", "just app test"),
    ("dart lockin_proto", "app/packages/lockin_proto/coverage/lcov.info", "just app test"),
    ("dart lockin_ui", "app/packages/lockin_ui/coverage/lcov.info", "just app test"),
    ("kotlin app", "app/apps/lockin/build/app/reports/coverage", "just app check"),
    ("kotlin lockin_enforcer", "app/apps/lockin/build/lockin_enforcer/reports/coverage", "just app check"),
    ("kotlin harness", "harness/android/app/build/reports/coverage", "just harness provision"),
    ("extensions", "extensions/coverage/lcov.info", "just ext test"),
)


@dataclass
class Bucket:
    files: int = 0
    code: int = 0
    comment: int = 0
    blank: int = 0
    tests: int = 0

    def add(self, other: "Bucket") -> None:
        self.files += other.files
        self.code += other.code
        self.comment += other.comment
        self.blank += other.blank
        self.tests += other.tests


@dataclass
class Report:
    name: str
    path: Path
    hit: int
    total: int
    # repo-relative production path -> line number -> execution count
    lines: dict[str, dict[int, int]] = field(default_factory=dict)
    mtime: datetime | None = None


def package_of(rel: str) -> str:
    parts = rel.split("/")
    if parts[0] == "crates" and len(parts) > 1:
        return parts[1]
    if parts[0] == "app" and len(parts) > 2 and parts[1] in ("apps", "packages"):
        return parts[2]
    if rel == "justfile" or parts[0] == "scripts":
        return "scripts"
    return parts[0]


def is_generated(path: Path) -> bool:
    name = path.name
    if name.endswith((".g.dart", ".g.kt", ".freezed.dart", ".mocks.dart")):
        return True
    return name.startswith("generated_plugin_registrant.")


def is_test_path(rel: str) -> bool:
    parts = rel.split("/")
    name = parts[-1]
    if "test" in parts or "tests" in parts:
        return True
    return name.endswith(
        ("_test.dart", "_test.rs", "Test.kt", ".test.ts", ".test.tsx", ".spec.ts")
    )


def _try_raw(line: str, i: int) -> tuple[int, int] | None:
    """Rust raw string starting at i. Returns (hashes, index of opening quote) or None."""
    if i >= len(line) or line[i] != "r":
        return None
    k = i + 1
    hashes = 0
    while k < len(line) and line[k] == "#":
        hashes += 1
        k += 1
    if k < len(line) and line[k] == '"':
        return hashes, k
    return None


def _open_delim(line: str, i: int, kind: str) -> tuple[str, object, int] | None:
    """If a string or comment-like delimiter starts at i, return (mode, extra, new_index)."""
    rest = line[i:]
    if kind == "rs":
        for prefix in ("br", "cr", "b", "c"):
            if rest.startswith(prefix):
                raw = _try_raw(line, i + len(prefix))
                if raw is not None:
                    hashes, quote_at = raw
                    return "raw", hashes, quote_at + 1
        raw = _try_raw(line, i)
        if raw is not None:
            hashes, quote_at = raw
            return "raw", hashes, quote_at + 1
        if rest.startswith("b'") or rest.startswith("b\""):
            return "str", (rest[1], False), i + 2
        if rest.startswith("'"):
            # 'a', '\n', '\\', or a lifetime ('static, 'a).
            if len(rest) >= 4 and rest[1] == "\\" and rest[3] == "'":
                return "str", ("'", False), i + 1
            if len(rest) >= 3 and rest[1] != "\\" and rest[2] == "'":
                return "str", ("'", False), i + 1
            return None
    if kind in ("dart", "py", "kt"):
        for quote in ("'''", '"""', "'", '"'):
            prefix = ""
            if kind in ("dart", "py") and i > 0 and line[i - 1] in "rRbBuUfF":
                prev = i - 1
                if prev == 0 or not (line[prev - 1].isalnum() or line[prev - 1] == "_"):
                    prefix = "raw"
            if rest.startswith(quote):
                if len(quote) == 3:
                    return "triple", quote, i + 3
                return "str", (quote, prefix == "raw"), i + 1
    if kind == "ts" and rest.startswith("`"):
        return "template", 0, i + 1
    if rest.startswith('"') or (kind != "rs" and rest.startswith("'")):
        return "str", (rest[0], False), i + 1
    return None


def feed(line: str, state: tuple[str, object], kind: str) -> tuple[str, str, tuple[str, object]]:
    mode, extra = state
    chunks: list[str] = []
    saw_comment = False
    i = 0
    while i < len(line):
        if mode == "block":
            saw_comment = True
            end = line.find("*/", i)
            if end < 0:
                i = len(line)
                break
            i = end + 2
            mode, extra = "normal", 0
            continue
        if mode == "raw":
            term = '"' + ("#" * int(extra))  # type: ignore[arg-type]
            end = line.find(term, i)
            if end < 0:
                chunks.append(line[i:])
                i = len(line)
                break
            chunks.append(line[i : end + len(term)])
            i = end + len(term)
            mode, extra = "normal", 0
            continue
        if mode == "triple":
            term = str(extra)
            end = line.find(term, i)
            if end < 0:
                chunks.append(line[i:])
                i = len(line)
                break
            chunks.append(line[i : end + len(term)])
            i = end + len(term)
            mode, extra = "normal", 0
            continue
        if mode == "template":
            depth = int(extra)  # type: ignore[arg-type]
            while i < len(line):
                ch = line[i]
                if ch == "\\" and depth == 0:
                    chunks.append(line[i : i + 2])
                    i += 2
                    continue
                if ch == "`" and depth == 0:
                    chunks.append("`")
                    i += 1
                    mode, extra = "normal", 0
                    break
                if ch == "$" and i + 1 < len(line) and line[i + 1] == "{":
                    chunks.append("${")
                    i += 2
                    depth += 1
                    continue
                if ch == "}" and depth > 0:
                    chunks.append("}")
                    i += 1
                    depth -= 1
                    continue
                if depth > 0 and line.startswith("//", i):
                    saw_comment = True
                    extra = depth
                    i = len(line)
                    break
                if depth > 0 and line.startswith("/*", i):
                    saw_comment = True
                    mode, extra = "block", 0
                    i += 2
                    break
                chunks.append(ch)
                i += 1
            else:
                extra = depth
            continue
        if kind not in ("py", "sh") and line.startswith("//", i):
            saw_comment = True
            break
        if kind not in ("py", "sh") and line.startswith("/*", i):
            saw_comment = True
            mode = "block"
            i += 2
            continue
        if kind in ("py", "sh") and line[i] == "#" and (i == 0 or line[i - 1].isspace()):
            saw_comment = True
            break
        opened = _open_delim(line, i, kind)
        if opened is not None:
            new_mode, new_extra, new_i = opened
            chunks.append(line[i:new_i])
            i = new_i
            if new_mode == "str":
                quote, raw = new_extra  # type: ignore[misc]
                while i < len(line):
                    if not raw and line[i] == "\\":
                        chunks.append(line[i : i + 2])
                        i += 2
                        continue
                    chunks.append(line[i])
                    if line[i] == quote:
                        i += 1
                        break
                    i += 1
                continue
            mode, extra = new_mode, new_extra
            continue
        chunks.append(line[i])
        i += 1
    text = "".join(chunks)
    if text.strip():
        klass = "code"
    elif saw_comment:
        klass = "comment"
    else:
        klass = "blank"
    return klass, text, (mode, extra)


def scan(text: str, kind: str) -> tuple[Bucket, int]:
    bucket = Bucket(files=1)
    tests = 0
    state: tuple[str, object] = ("normal", 0)
    pattern = TEST_RE.get(kind)
    for line in text.splitlines():
        klass, code, state = feed(line, state, kind)
        if klass == "code":
            bucket.code += 1
            if pattern is not None:
                tests += len(pattern.findall(code))
        elif klass == "comment":
            bucket.comment += 1
        else:
            bucket.blank += 1
    bucket.tests = tests
    return bucket, tests


def walk_sources() -> tuple[dict[str, Bucket], dict[str, Bucket], dict[str, Bucket]]:
    by_area: dict[str, Bucket] = {}
    by_lang: dict[str, Bucket] = {}
    by_pkg: dict[str, Bucket] = {}
    roots = [ROOT / name for name in AREAS]
    justfile = ROOT / "justfile"
    files: list[Path] = []
    if justfile.is_file():
        files.append(justfile)
    for root in roots:
        if not root.is_dir():
            continue
        for dirpath, dirnames, filenames in os_walk(root):
            dirnames[:] = sorted(name for name in dirnames if name not in SKIP_DIRS)
            for name in filenames:
                files.append(Path(dirpath) / name)
    for path in files:
        if path.name == "justfile":
            lang, _family, kind = "Just", "hash", "sh"
        else:
            spec = LANG.get(path.suffix)
            if spec is None or is_generated(path):
                continue
            lang, _family, kind = spec
        try:
            data = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        if "\0" in data:
            continue
        bucket, _tests = scan(data, kind)
        rel = path.relative_to(ROOT).as_posix()
        area = "scripts" if rel == "justfile" else rel.split("/", 1)[0]
        pkg = package_of(rel)
        for group, key in ((by_area, area), (by_lang, lang), (by_pkg, pkg)):
            group.setdefault(key, Bucket()).add(bucket)
    return by_area, by_lang, by_pkg


def os_walk(root: Path):
    import os

    yield from os.walk(root)


def parse_lcov(text: str, base: Path) -> tuple[dict[str, dict[int, int]], int, int]:
    files: dict[str, dict[int, int]] = {}
    current: str | None = None
    lh = lf = 0
    total_lh = total_lf = 0
    for line in text.splitlines():
        if line.startswith("SF:"):
            current = _rel_source(line[3:], base)
            if current is not None:
                files.setdefault(current, {})
        elif line.startswith("DA:") and current is not None:
            num, _, count = line[3:].partition(",")
            try:
                files[current][int(num)] = int(count)
            except ValueError:
                continue
        elif line.startswith("LH:"):
            lh = _int_suffix(line)
        elif line.startswith("LF:"):
            lf = _int_suffix(line)
        elif line == "end_of_record":
            total_lh += lh
            total_lf += lf
            lh = lf = 0
            current = None
    return files, total_lh, total_lf


def _int_suffix(line: str) -> int:
    try:
        return int(line.split(":", 1)[1])
    except (IndexError, ValueError):
        return 0


def _rel_source(raw: str, base: Path) -> str | None:
    path = Path(raw)
    if not path.is_absolute():
        path = (base / path).resolve()
    else:
        path = path.resolve()
    try:
        rel = path.relative_to(ROOT).as_posix()
    except ValueError:
        return None
    if is_test_path(rel) or is_generated(path):
        return None
    if any(part in SKIP_DIRS for part in rel.split("/")):
        return None
    return rel


def parse_jacoco(path: Path) -> tuple[dict[str, dict[int, int]], int, int]:
    files: dict[str, dict[int, int]] = {}
    try:
        root = ET.parse(path).getroot()
    except ET.ParseError:
        return files, 0, 0
    hit = total = 0
    for counter in root.findall("counter"):
        if counter.get("type") == "LINE":
            covered = int(counter.get("covered") or 0)
            missed = int(counter.get("missed") or 0)
            hit, total = covered, covered + missed
    # Source file names in JaCoCo are not full paths. Keep the report totals
    # and attribute lines only when a matching project file is unambiguous.
    names: dict[str, list[Path]] = {}
    for source in root.iter("sourcefile"):
        name = source.get("name")
        if not name:
            continue
        lines: dict[int, int] = {}
        for line in source.findall("line"):
            try:
                nr = int(line.get("nr") or 0)
                ci = int(line.get("ci") or 0)
            except ValueError:
                continue
            lines[nr] = ci
        match = _find_source(name, names)
        if match is not None:
            rel = match.relative_to(ROOT).as_posix()
            if not is_test_path(rel):
                files[rel] = lines
    return files, hit, total


def _find_source(name: str, cache: dict[str, list[Path]]) -> Path | None:
    if name not in cache:
        found: list[Path] = []
        for area in ("app", "crates", "server"):
            base = ROOT / area
            if not base.is_dir():
                continue
            for dirpath, dirnames, filenames in os_walk(base):
                dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
                if name in filenames:
                    found.append(Path(dirpath) / name)
        cache[name] = found
    found = cache[name]
    if len(found) == 1:
        return found[0]
    return None


def discover() -> list[Report]:
    found: list[Path] = []
    coverage = ROOT / "target" / "coverage"
    if coverage.is_dir():
        found.extend(sorted(coverage.glob("*.lcov")))
    for area in ("app", "extensions"):
        base = ROOT / area
        if not base.is_dir():
            continue
        for dirpath, dirnames, filenames in os_walk(base):
            dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS or d == "coverage"]
            # Walk into coverage dirs, but not build output except jacoco reports.
            if Path(dirpath).name == "build":
                dirnames[:] = [d for d in dirnames if d in {"reports", "app", "lockin_enforcer", "wear"}]
            if Path(dirpath).name == "coverage":
                if "lcov.info" in filenames:
                    found.append(Path(dirpath) / "lcov.info")
                elif "coverage-summary.json" in filenames:
                    found.append(Path(dirpath) / "coverage-summary.json")
            if "report.xml" in filenames and "coverage" in dirpath.replace("\\", "/"):
                found.append(Path(dirpath) / "report.xml")
    # Flutter redirects Gradle output under app/apps/lockin/build.
    for gradle_build in (
        ROOT / "app" / "apps" / "lockin" / "build",
        ROOT / "harness" / "android" / "app" / "build",
        ROOT / "harness" / "android" / "build",
    ):
        if not gradle_build.is_dir():
            continue
        for dirpath, dirnames, filenames in os_walk(gradle_build):
            parts = set(Path(dirpath).parts)
            if "intermediates" in parts or "outputs" in parts or "tmp" in parts:
                dirnames[:] = []
                continue
            if "report.xml" in filenames and "coverage" in dirpath:
                found.append(Path(dirpath) / "report.xml")
    reports: list[Report] = []
    seen: set[Path] = set()
    have_ext_lcov = any(path.name == "lcov.info" and "extensions" in path.parts for path in found)
    for path in found:
        path = path.resolve()
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        if have_ext_lcov and path.name == "coverage-summary.json":
            continue
        report = _load_report(path)
        if report is not None:
            reports.append(report)
    return reports


def _load_report(path: Path) -> Report | None:
    mtime = datetime.fromtimestamp(path.stat().st_mtime)
    rel = path.relative_to(ROOT).as_posix()
    if path.suffix == ".lcov" or path.name == "lcov.info":
        files, hit, total = parse_lcov(path.read_text(encoding="utf-8", errors="replace"), path.parent.parent)
        # Prefer the filtered production lines when the file recorded them.
        if files:
            hit, total = _count_lines(files)
        return Report(_suite_name(rel), path, hit, total, files, mtime)
    if path.suffix == ".xml":
        files, hit, total = parse_jacoco(path)
        if files:
            hit, total = _count_lines(files)
        return Report(_suite_name(rel), path, hit, total, files, mtime)
    if path.name == "coverage-summary.json":
        data = json.loads(path.read_text(encoding="utf-8"))
        lines = data.get("total", {}).get("lines", {})
        total = int(lines.get("total") or 0)
        hit = int(lines.get("covered") or 0)
        return Report("extensions", path, hit, total, {}, mtime)
    return None


def _suite_name(rel: str) -> str:
    if rel.startswith("target/coverage/") and rel.endswith(".lcov"):
        return "rust " + Path(rel).stem
    if rel.endswith("/coverage/lcov.info"):
        parent = Path(rel).parent.parent.name
        if parent == "extensions":
            return "extensions"
        return "dart " + parent
    if "coverage" in rel and rel.endswith("report.xml"):
        if rel.startswith("harness/"):
            return "kotlin harness"
        parts = Path(rel).parts
        if "build" in parts:
            i = parts.index("build")
            if i + 1 < len(parts) and parts[i + 1] != "reports":
                return "kotlin " + parts[i + 1]
        return "kotlin"
    return rel


def _count_lines(files: dict[str, dict[int, int]]) -> tuple[int, int]:
    total = 0
    hit = 0
    for lines in files.values():
        total += len(lines)
        hit += sum(1 for count in lines.values() if count > 0)
    return hit, total


def merge_lines(reports: list[Report]) -> dict[str, dict[int, int]]:
    merged: dict[str, dict[int, int]] = {}
    for report in reports:
        for rel, lines in report.lines.items():
            bucket = merged.setdefault(rel, {})
            for number, count in lines.items():
                if number not in bucket or count > bucket[number]:
                    bucket[number] = count
    return merged


def coverage_by_package(merged: dict[str, dict[int, int]]) -> dict[str, tuple[int, int]]:
    out: dict[str, tuple[int, int]] = {}
    for rel, lines in merged.items():
        pkg = package_of(rel)
        hit, total = out.get(pkg, (0, 0))
        total += len(lines)
        hit += sum(1 for count in lines.values() if count > 0)
        out[pkg] = (hit, total)
    return out


def fmt_int(value: int) -> str:
    return f"{value:,}"


def fmt_pct(hit: int, total: int) -> str:
    if total <= 0:
        return "—"
    return f"{(100.0 * hit / total):.1f}%"


def print_table(headers: list[str], rows: list[list[str]]) -> None:
    widths = [len(cell) for cell in headers]
    for row in rows:
        for i, cell in enumerate(row):
            widths[i] = max(widths[i], len(cell))
    def emit(row: list[str]) -> None:
        cells = []
        for i, cell in enumerate(row):
            cells.append(cell.ljust(widths[i]) if i == 0 else cell.rjust(widths[i]))
        print("  " + "  ".join(cells))
    emit(headers)
    print("  " + "  ".join("-" * width for width in widths))
    for row in rows:
        emit(row)


def missing_reports(present: set[str]) -> list[tuple[str, str]]:
    missing: list[tuple[str, str]] = []
    for name, _path, command in EXPECTED:
        # A jacoco directory match: any present suite with that name.
        if name in present:
            continue
        if name.startswith("kotlin ") and any(item.startswith(name) for item in present):
            continue
        missing.append((command, name))
    return missing


def render(by_area: dict[str, Bucket], by_lang: dict[str, Bucket], by_pkg: dict[str, Bucket], reports: list[Report]) -> None:
    total = Bucket()
    for bucket in by_area.values():
        total.add(bucket)
    merged = merge_lines(reports)
    merged_hit, merged_total = _count_lines(merged)
    # Summary-only reports (no per-line map) still count in the headline.
    extra_hit = extra_total = 0
    for report in reports:
        if not report.lines and report.total:
            extra_hit += report.hit
            extra_total += report.total
    headline_hit = merged_hit + extra_hit
    headline_total = merged_total + extra_total
    if headline_total:
        coverage = (
            f"{fmt_pct(headline_hit, headline_total)} of "
            f"{fmt_int(headline_total)} reported lines"
        )
    else:
        coverage = "not collected"
    print("Lock-In v2")
    print(
        f"{fmt_int(total.files)} source files, {fmt_int(total.code)} code lines, "
        f"{fmt_int(total.tests)} tests, coverage {coverage}"
    )
    print()
    print("Code lines exclude blank lines and comments. Generated sources, v1, and")
    print("build output are excluded. Tests are declarations in source, so a call")
    print("inside a loop counts once. Coverage is read from the last test run.")
    print()
    print("Language")
    lang_rows = []
    for name in sorted(by_lang, key=lambda item: (-by_lang[item].code, item)):
        bucket = by_lang[name]
        lang_rows.append([
            name,
            fmt_int(bucket.files),
            fmt_int(bucket.code),
            fmt_int(bucket.comment),
            fmt_int(bucket.blank),
            fmt_int(bucket.tests),
        ])
    lang_rows.append([
        "total",
        fmt_int(total.files),
        fmt_int(total.code),
        fmt_int(total.comment),
        fmt_int(total.blank),
        fmt_int(total.tests),
    ])
    print_table(["Language", "Files", "Code", "Comment", "Blank", "Tests"], lang_rows)
    print()
    print("Packages")
    pkg_cov = coverage_by_package(merged)
    rank = {name: i for i, name in enumerate((
        "proto", "server", "extensions", "harness", "catalog", "scripts",
    ))}
    def pkg_key(name: str) -> tuple[int, str]:
        if name.startswith("lockin-") or name == "uniffi-bindgen":
            return (1, name)
        if (ROOT / "app" / "apps" / name).is_dir() or (ROOT / "app" / "packages" / name).is_dir():
            return (2, name)
        return (rank.get(name, 9), name)
    pkg_rows = []
    for name in sorted(by_pkg, key=pkg_key):
        bucket = by_pkg[name]
        hit, lines = pkg_cov.get(name, (0, 0))
        pkg_rows.append([
            name,
            fmt_int(bucket.files),
            fmt_int(bucket.code),
            fmt_int(bucket.tests),
            fmt_pct(hit, lines) if lines else "—",
        ])
    # The total is every source line. Coverage exists only for packages that
    # have a report, so a single percentage here would describe the reported
    # subset. That rollup is in the coverage section.
    pkg_rows.append([
        "total",
        fmt_int(total.files),
        fmt_int(total.code),
        fmt_int(total.tests),
        "—",
    ])
    print_table(["Package", "Files", "Code", "Tests", "Coverage"], pkg_rows)
    print()
    print("Areas")
    area_rows = []
    for name in AREAS:
        bucket = by_area.get(name)
        if bucket is None:
            continue
        area_rows.append([
            name,
            fmt_int(bucket.files),
            fmt_int(bucket.code),
            fmt_int(bucket.comment),
            fmt_int(bucket.blank),
            fmt_int(bucket.tests),
        ])
    print_table(["Area", "Files", "Code", "Comment", "Blank", "Tests"], area_rows)
    print()
    print("Coverage reports")
    if not reports:
        print("  No coverage files yet.")
    else:
        rows = []
        for report in sorted(reports, key=lambda item: item.name):
            when = report.mtime.strftime("%Y-%m-%d %H:%M") if report.mtime else ""
            rel = report.path.relative_to(ROOT).as_posix()
            rows.append([
                report.name,
                fmt_int(report.hit),
                fmt_int(report.total),
                fmt_pct(report.hit, report.total),
                when,
                rel,
            ])
        rows.append([
            "merged",
            fmt_int(headline_hit),
            fmt_int(headline_total),
            fmt_pct(headline_hit, headline_total),
            "",
            "overlapping lines once",
        ])
        print_table(["Suite", "Hit", "Lines", "%", "Updated", "Report"], rows)
        print()
        print("Coverage is production lines in those files. Test files and generated")
        print("code are left out. A line hit by any report counts as hit.")
    present = {report.name for report in reports}
    missing = missing_reports(present)
    if missing:
        print()
        print("Not collected yet:")
        shown: set[tuple[str, str]] = set()
        for command, name in missing:
            item = (command, name)
            if item in shown:
                continue
            shown.add(item)
            print(f"  {command:<22} {name}")
        if any(name.startswith("rust ") for _command, name in missing):
            print()
            print("Rust reports need the coverage tool, then a test run:")
            print("  rustup component add llvm-tools-preview")
            print("  cargo install cargo-llvm-cov --locked")
            print("Until then the Rust test recipes still run the tests and write no file.")


def self_test() -> None:
    sample = '''
fn main() {
    let x = 1; // kept
    /* block
       still
    */
    let s = r#"
// not a comment
"#;
    let life = 'static;
    let ch = 'a';
}

// only comment
'''
    bucket, _ = scan(sample, "rs")
    # main, let x, let s, the raw line, closing raw, let life, let ch, closing brace
    if bucket.code != 8 or bucket.comment != 4:
        raise SystemExit(f"rust scan failed: code={bucket.code} comment={bucket.comment} blank={bucket.blank}")
    tests, _ = scan("#[test]\nfn a() {}\n#[tokio::test]\nfn b() {}\n// #[test]\n", "rs")
    if tests.tests != 2:
        raise SystemExit(f"rust tests failed: {tests.tests}")
    dart, _ = scan("void main() {\n  test('a', () {});\n  testWidgets('b', (t) {});\n  // test('no', () {});\n}\n", "dart")
    if dart.tests != 2 or dart.code != 4:
        raise SystemExit(f"dart scan failed: code={dart.code} tests={dart.tests}")
    kt, _ = scan("@Test\nfun a() {}\n// @Test\n", "kt")
    if kt.tests != 1:
        raise SystemExit(f"kotlin tests failed: {kt.tests}")
    ts, _ = scan("it('keeps', () => {});\n/a/.test(url);\n", "ts")
    if ts.tests != 1:
        raise SystemExit(f"ts tests failed: {ts.tests}")
    lcov = "SF:lib/a.dart\nDA:1,1\nDA:2,0\nLH:1\nLF:2\nend_of_record\n"
    # parse_lcov drops files outside the repo, so only check the raw counter path
    # by pointing SF at this script, which is production source.
    script = Path(__file__).resolve()
    lcov = f"SF:{script}\nDA:1,2\nDA:2,0\nLH:1\nLF:2\nend_of_record\n"
    files, hit, total = parse_lcov(lcov, ROOT)
    if hit != 1 or total != 2 or not files:
        raise SystemExit(f"lcov parse failed: hit={hit} total={total} files={len(files)}")
    merged = merge_lines([
        Report("a", script, 1, 2, {"scripts/stats.py": {1: 1, 2: 0}}, None),
        Report("b", script, 1, 2, {"scripts/stats.py": {2: 3, 3: 0}}, None),
    ])
    hit, total = _count_lines(merged)
    if hit != 2 or total != 3:
        raise SystemExit(f"merge failed: hit={hit} total={total}")
    print("stats self-test ok")


def main() -> None:
    if "--self-test" in sys.argv:
        self_test()
        return
    by_area, by_lang, by_pkg = walk_sources()
    render(by_area, by_lang, by_pkg, discover())


if __name__ == "__main__":
    main()
