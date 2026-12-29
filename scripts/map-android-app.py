#!/usr/bin/env python3
"""Inspect, navigate, and export sanitized Android view hierarchies over ADB.

Designed for mapping app surfaces (Instagram, YouTube, Discord, etc.) into
Lock-In v2 `harness/replays/<id>/window.xml` fixtures and catalog selectors.

Uses `adb shell dumpsys activity <pkg>` for ~100ms animation-proof hierarchy
capture (visibility, selected state, resource IDs, absolute screen bounds,
active fragments) and optionally merges `uiautomator dump` text/content-desc
when the window reaches idle.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from pathlib import Path
from xml.sax.saxutils import escape


VIEW_LINE_RE = re.compile(
    r"^(?P<indent>\s*)(?P<cls>[^\s{]+)\{"
    r"(?P<hash>[0-9a-f]+)\s+"
    r"(?P<flags1>[A-Za-z.]{9})\s+"
    r"(?P<flags2>[A-Za-z.]{8})\s+"
    r"(?P<l>-?\d+),(?P<t>-?\d+)-(?P<r>-?\d+),(?P<b>-?\d+)"
    r"(?:\s+#(?P<id_hex>[0-9a-f]+)(?:\s+(?P<res_id>[^\s}]+))?)?"
    r".*\}$"
)

ACTIVITY_RE = re.compile(
    r"^\s*ACTIVITY\s+(?P<comp>[^\s]+)\s+[0-9a-f]+\s+pid=(?P<pid>\d+)"
)
RESUMED_RE = re.compile(r"mResumed=(true|false)")
FRAGMENT_RE = re.compile(r"^\s*#\d+:\s+(?P<frag>[^\s{]+)\{[^}]*\}")
FOCUS_RE = re.compile(r"mCurrentFocus=Window\{[^ ]+\s+u\d+\s+(?P<win>[^}]+)\}")


@dataclass
class ViewNode:
    depth: int
    class_name: str
    visibility: str  # V, I, G
    focusable: bool
    enabled: bool
    clickable: bool
    selected: bool
    focused: bool
    rel_bounds: tuple[int, int, int, int]
    abs_bounds: tuple[int, int, int, int]
    effective_visible: bool
    view_id: str
    package_name: str
    text: str = ""
    content_desc: str = ""


@dataclass
class ActivityDump:
    activity: str = ""
    focused_window: str = ""
    fragments: list[str] = field(default_factory=list)
    nodes: list[ViewNode] = field(default_factory=list)


def run_adb(serial: str | None, args: list[str], timeout: float = 10.0) -> str:
    cmd = ["adb"]
    if serial:
        cmd.extend(["-s", serial])
    cmd.extend(args)
    proc = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    return proc.stdout


def get_focused_window(serial: str | None) -> str:
    out = run_adb(serial, ["shell", "dumpsys", "window"], timeout=5.0)
    for line in out.splitlines():
        m = FOCUS_RE.search(line)
        if m:
            return m.group("win").strip()
    return ""


def normalize_res_id(raw: str | None, pkg: str) -> str:
    if not raw:
        return ""
    if raw.startswith("app:id/"):
        return f"{pkg}:id/{raw[len('app:id/'):]}"
    return raw


def parse_dumpsys_activity(raw: str, pkg: str) -> ActivityDump:
    # Split into ACTIVITY blocks and pick the resumed (or last) activity for pkg.
    blocks: list[tuple[str, bool, list[str]]] = []
    cur_comp = ""
    cur_resumed = False
    cur_lines: list[str] = []

    for line in raw.splitlines():
        m = ACTIVITY_RE.match(line)
        if m:
            if cur_comp:
                blocks.append((cur_comp, cur_resumed, cur_lines))
            cur_comp = m.group("comp")
            cur_resumed = False
            cur_lines = [line]
        elif cur_comp:
            cur_lines.append(line)
            rm = RESUMED_RE.search(line)
            if rm and not cur_resumed and "Local Activity" in "\n".join(cur_lines[-6:]):
                cur_resumed = rm.group(1) == "true"
    if cur_comp:
        blocks.append((cur_comp, cur_resumed, cur_lines))

    chosen_comp = ""
    chosen_lines: list[str] = []
    for comp, resumed, lines in blocks:
        if resumed:
            chosen_comp, chosen_lines = comp, lines
            break
    if not chosen_lines and blocks:
        chosen_comp, _, chosen_lines = blocks[-1]

    dump = ActivityDump(activity=chosen_comp)

    in_fragments = False
    in_views = False
    # Stack of (indent_len, abs_left, abs_top, eff_visible, scroll_x, scroll_y)
    stack: list[tuple[int, int, int, bool]] = []
    seen_frags: set[str] = set()

    for line in chosen_lines:
        stripped = line.strip()
        if stripped.startswith("Active Fragments"):
            in_fragments = True
            continue
        if stripped.startswith("View Hierarchy:"):
            in_fragments = False
            in_views = True
            stack.clear()
            continue
        if in_views and stripped.startswith("Looper ("):
            in_views = False
            continue

        if in_fragments:
            fm = FRAGMENT_RE.match(line)
            if fm:
                fname = fm.group("frag")
                if fname not in seen_frags and not fname.startswith("androidx.lifecycle"):
                    seen_frags.add(fname)
                    dump.fragments.append(fname)

        if in_views:
            vm = VIEW_LINE_RE.match(line)
            if not vm:
                continue
            indent = len(vm.group("indent"))
            while stack and stack[-1][0] >= indent:
                stack.pop()
            parent_l, parent_t, parent_vis = (
                (stack[-1][1], stack[-1][2], stack[-1][3]) if stack else (0, 0, True)
            )
            rel_l = int(vm.group("l"))
            rel_t = int(vm.group("t"))
            rel_r = int(vm.group("r"))
            rel_b = int(vm.group("b"))
            abs_l = parent_l + rel_l
            abs_t = parent_t + rel_t
            abs_r = parent_l + rel_r
            abs_b = parent_t + rel_b

            flags1 = vm.group("flags1")
            flags2 = vm.group("flags2")
            vis = flags1[0]
            focusable = flags1[1] == "F"
            enabled = flags1[2] == "E"
            clickable = flags1[6] == "C"
            focused = flags2[0] == "F"
            selected = flags2[2] == "S"
            has_area = (abs_r > abs_l) and (abs_b > abs_t)
            on_screen = (abs_r > 0) and (abs_b > 0) and (abs_l < 1080) and (abs_t < 2410)
            eff_vis = parent_vis and (vis == "V") and has_area and on_screen

            res_id = normalize_res_id(vm.group("res_id"), pkg)
            node = ViewNode(
                depth=len(stack),
                class_name=vm.group("cls"),
                visibility=vis,
                focusable=focusable,
                enabled=enabled,
                clickable=clickable,
                selected=selected,
                focused=focused,
                rel_bounds=(rel_l, rel_t, rel_r, rel_b),
                abs_bounds=(abs_l, abs_t, abs_r, abs_b),
                effective_visible=eff_vis,
                view_id=res_id,
                package_name=pkg,
            )
            dump.nodes.append(node)
            stack.append((indent, abs_l, abs_t, parent_vis and (vis == "V")))

    return dump


def try_uiautomator_xml(serial: str | None, timeout: float = 4.0) -> str | None:
    try:
        out = run_adb(serial, ["shell", "uiautomator", "dump", "/dev/tty"], timeout=timeout)
    except subprocess.TimeoutExpired:
        return None
    idx = out.find("<?xml")
    if idx == -1:
        idx = out.find("<hierarchy")
    if idx == -1:
        return None
    end = out.rfind("</hierarchy>")
    if end == -1:
        return None
    return out[idx : end + len("</hierarchy>")]


def sanitize_text(text: str, view_id: str) -> str:
    """Keep structural UI chrome labels; scrub personal usernames/messages/captions."""
    cleaned = text.strip()
    if not cleaned:
        return ""
    safe_exact = {
        "Home", "Search", "Explore", "Reels", "Direct", "Messages", "Profile",
        "Following", "Favorites", "For you", "Posts", "Tagged", "Saved",
        "Primary", "General", "Requests", "Channels", "Notes", "Activity",
        "Notifications", "Comments", "Add a comment...", "Message...",
        "Search", "Ask Meta AI or Search", "Your story", "Create", "New post",
        "Story", "Reel", "Live", "Edit profile", "Share profile", "Follow",
        "Following", "Message", "Email", "Accounts", "Audio", "Tags", "Places",
        "Top", "Recent", "Suggested for you", "Sponsored", "See all",
        "Settings and activity", "Close", "Back", "More", "Share", "Like",
        "Comment", "Save", "Send", "Camera", "Audio call", "Video call",
    }
    if cleaned in safe_exact:
        return cleaned
    lower_id = view_id.lower()
    if any(
        tok in lower_id
        for tok in (
            "username", "title", "message", "caption", "comment", "note",
            "inbox_row", "thread", "subtitle", "bio", "name", "header_text",
        )
    ):
        return "sample_text"
    # Scrub handles or long freeform user text
    if "@" in cleaned or len(cleaned) > 36:
        return "sample_text"
    return cleaned


def merge_uiautomator_labels(dump: ActivityDump, raw_xml: str) -> None:
    try:
        root = ET.fromstring(raw_xml)
    except ET.ParseError:
        return
    by_id_bounds: dict[tuple[str, str], tuple[str, str]] = {}
    by_id_only: dict[str, tuple[str, str]] = {}
    for elem in root.iter("node"):
        rid = elem.attrib.get("resource-id", "")
        b = elem.attrib.get("bounds", "")
        txt = elem.attrib.get("text", "")
        desc = elem.attrib.get("content-desc", "")
        if not txt and not desc:
            continue
        if rid and b:
            by_id_bounds[(rid, b)] = (txt, desc)
        if rid and rid not in by_id_only:
            by_id_only[rid] = (txt, desc)
    for node in dump.nodes:
        l, t, r, b = node.abs_bounds
        bstr = f"[{l},{t}][{r},{b}]"
        hit = by_id_bounds.get((node.view_id, bstr)) or by_id_only.get(node.view_id)
        if hit:
            node.text, node.content_desc = hit


def print_summary(dump: ActivityDump, show_all_ids: bool = False) -> None:
    print(f"Focused Window : {dump.focused_window}")
    print(f"Activity       : {dump.activity}")
    if dump.fragments:
        print(f"Fragments ({len(dump.fragments)}): {', '.join(dump.fragments[:15])}")
    print(f"Total Views    : {len(dump.nodes)}")

    selected = [n for n in dump.nodes if n.selected and n.view_id]
    if selected:
        print("\nSelected Views:")
        for n in selected:
            l, t, r, b = n.abs_bounds
            print(
                f"  [S {'V' if n.effective_visible else n.visibility}] "
                f"{n.view_id} ({n.class_name.split('.')[-1]}) "
                f"bounds=[{l},{t}][{r},{b}] center=({(l+r)//2},{(t+b)//2})"
            )

    print("\nVisible Key Views (with resource-id):")
    seen: set[tuple[str, tuple[int, int, int, int]]] = set()
    count = 0
    for n in dump.nodes:
        if not n.view_id:
            continue
        if not show_all_ids and not n.effective_visible:
            continue
        l, t, r, b = n.abs_bounds
        if not show_all_ids and (r <= 0 or b <= 0 or l >= 1200 or t >= 2600):
            continue
        key = (n.view_id, n.abs_bounds)
        if key in seen:
            continue
        seen.add(key)
        flags = (
            ("V" if n.effective_visible else n.visibility)
            + ("S" if n.selected else ".")
            + ("C" if n.clickable else ".")
            + ("F" if n.focused else ".")
        )
        short_cls = n.class_name.split(".")[-1]
        label = ""
        if n.text or n.content_desc:
            label = f" text={n.text!r} desc={n.content_desc!r}"
        print(
            f"  [{flags}] {n.view_id} ({short_cls}) "
            f"[{l},{t}][{r},{b}] cx={(l+r)//2} cy={(t+b)//2}{label}"
        )
        count += 1
        if not show_all_ids and count >= 90:
            print("  ... (truncated; pass --all for full list)")
            break


def export_sanitized_xml(dump: ActivityDump, out_path: Path, pkg: str) -> None:
    activity = dump.activity
    if "/" in activity:
        p, c = activity.split("/", 1)
        activity = f"{p}{c}" if c.startswith(".") else c

    lines = [f'<hierarchy activity="{escape(activity)}">']
    for n in dump.nodes:
        # Keep nodes that have a resource-id, text, content-desc, or are WebView/EditText/selected.
        interesting = bool(
            n.view_id
            or n.text
            or n.content_desc
            or n.selected
            or "WebView" in n.class_name
            or "EditText" in n.class_name
        )
        if not interesting:
            continue
        if not n.effective_visible and not n.selected:
            continue
        l, t, r, b = n.abs_bounds
        txt = sanitize_text(n.text, n.view_id)
        desc = sanitize_text(n.content_desc, n.view_id)
        lines.append(
            "  <node "
            f'text="{escape(txt)}" '
            f'resource-id="{escape(n.view_id)}" '
            f'class="{escape(n.class_name)}" '
            f'package="{escape(n.package_name or pkg)}" '
            f'content-desc="{escape(desc)}" '
            f'focused="{"true" if n.focused else "false"}" '
            f'selected="{"true" if n.selected else "false"}" '
            f'visible-to-user="{"true" if n.effective_visible else "false"}" '
            f'bounds="[{l},{t}][{r},{b}]" />'
        )
    lines.append("</hierarchy>\n")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines), encoding="utf-8")


def capture(serial: str | None, pkg: str, try_uia: bool = False) -> ActivityDump:
    raw = run_adb(serial, ["shell", "dumpsys", "activity", pkg], timeout=10.0)
    dump = parse_dumpsys_activity(raw, pkg)
    dump.focused_window = get_focused_window(serial)
    if try_uia:
        uia = try_uiautomator_xml(serial, timeout=4.0)
        if uia:
            merge_uiautomator_labels(dump, uia)
    return dump


def main() -> int:
    parser = argparse.ArgumentParser(description="Map Android app surfaces over ADB.")
    parser.add_argument("--serial", "-s", default=None, help="ADB device serial")
    parser.add_argument("--pkg", default="com.instagram.android", help="Target package")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_ins = sub.add_parser("inspect", help="Inspect current screen hierarchy")
    p_ins.add_argument("--all", action="store_true", help="Include offscreen/non-visible nodes")
    p_ins.add_argument("--uia", action="store_true", help="Also try uiautomator dump for labels")

    p_tap = sub.add_parser("tap", help="Tap a node by view_id or coordinates, then inspect")
    p_tap.add_argument("--id", dest="view_id", default=None, help="Full or suffix resource-id")
    p_tap.add_argument("--index", type=int, default=0, help="Match index if multiple nodes share id")
    p_tap.add_argument("--xy", nargs=2, type=int, default=None, help="Explicit X Y tap coords")
    p_tap.add_argument("--wait", type=float, default=1.4, help="Seconds to wait after tap")

    p_back = sub.add_parser("back", help="Send KEYCODE_BACK and inspect")
    p_back.add_argument("--wait", type=float, default=1.0)

    p_dump = sub.add_parser("dump-xml", help="Export sanitized replay window.xml")
    p_dump.add_argument("--out", required=True, help="Output XML path")
    p_dump.add_argument("--uia", action="store_true", help="Try uiautomator dump for labels")

    args = parser.parse_args()

    if args.cmd == "inspect":
        dump = capture(args.serial, args.pkg, try_uia=args.uia)
        print_summary(dump, show_all_ids=args.all)
        return 0

    if args.cmd == "tap":
        if args.xy:
            x, y = args.xy
        elif args.view_id:
            dump = capture(args.serial, args.pkg)
            matches = [
                n
                for n in dump.nodes
                if n.effective_visible
                and (n.view_id == args.view_id or n.view_id.endswith(f"/{args.view_id}"))
            ]
            if not matches:
                print(f"No visible node matching {args.view_id}", file=sys.stderr)
                return 1
            idx = min(args.index, len(matches) - 1)
            l, t, r, b = matches[idx].abs_bounds
            x, y = (l + r) // 2, (t + b) // 2
            print(f"Tapping {matches[idx].view_id} at ({x}, {y})...")
        else:
            print("Provide --id or --xy", file=sys.stderr)
            return 2
        run_adb(args.serial, ["shell", "input", "tap", str(x), str(y)])
        time.sleep(args.wait)
        dump = capture(args.serial, args.pkg)
        print_summary(dump)
        return 0

    if args.cmd == "back":
        run_adb(args.serial, ["shell", "input", "keyevent", "KEYCODE_BACK"])
        time.sleep(args.wait)
        dump = capture(args.serial, args.pkg)
        print_summary(dump)
        return 0

    if args.cmd == "dump-xml":
        dump = capture(args.serial, args.pkg, try_uia=args.uia)
        export_sanitized_xml(dump, Path(args.out), args.pkg)
        print(f"Wrote {args.out} ({len(dump.nodes)} raw views, activity={dump.activity})")
        return 0

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
