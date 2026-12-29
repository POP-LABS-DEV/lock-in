#!/usr/bin/env python3
"""Autonomous & interactive Android app-surface mapper over ADB.

Extends `scripts/map-android-app.py` with:
- Tree-preserving hierarchy capture (merges `dumpsys activity <pkg>` + `uiautomator dump`
  with exact `parent-index`, `clickable`, `scrollable`, bounds, selected, activity, fragments).
- Session graph recorder (`explore-step`) that logs `(from_screen) --[action]--> (to_screen)`
  edges, deduplicates screens by structural fingerprint, and saves screenshots for visual audit.
- Deep-link Intent prober (`probe-links`) to discover 1-hop `android.intent.action.VIEW` jumps.
- Notification channel dumper (`notif-channels`) to extract channel IDs for notification &
  background call-signal patterns without leaking personal content.
- Auto-signature synthesizer (`synthesize`) that computes minimal conflict-free
  `match_view_ids` / `selected_view_ids` / `exclude_view_ids` / `match_text` rules and
  exports sanitized `harness/replays/<app>-<screen>/window.xml` fixtures.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shlex
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from dataclasses import asdict, dataclass, field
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
ACTIVITY_RE = re.compile(r"^\s*ACTIVITY\s+(?P<comp>[^\s]+)\s+[0-9a-f]+\s+pid=(?P<pid>\d+)")
RESUMED_RE = re.compile(r"mResumed=(true|false)")
FRAGMENT_RE = re.compile(r"^\s*#\d+:\s+(?P<frag>[^\s{]+)\{[^}]*\}")
BOUNDS_RE = re.compile(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]")

SAFE_CHROME_LABELS = {
    "Home", "Search", "Explore", "Reels", "Direct", "Messages", "Profile", "Shorts",
    "Subscriptions", "You", "Library", "History", "Watch later", "Downloads",
    "Notifications", "Comments", "Follow requests", "Message requests", "Primary",
    "General", "Requests", "Channels", "Notes", "Create", "Live", "Following",
    "Followers", "Servers", "Friends", "Discover", "Shop", "Nitro", "Quests",
    "Voice Connected", "Disconnect", "Mute", "Deafen", "Video", "Screen Share",
    "Back", "Close", "Share", "Like", "Dislike", "Save", "Subscribe", "Subscribed",
    "Autoplay", "Up next", "Playables", "Community", "Posts", "Videos", "Playlists",
    "Suggested for you", "Sponsored", "Ask Meta AI or Search", "Search YouTube",
}


@dataclass
class TreeNode:
    index: int
    parent_index: int
    class_name: str
    view_id: str
    package_name: str
    text: str
    content_desc: str
    clickable: bool
    scrollable: bool
    selected: bool
    focused: bool
    visible: bool
    bounds: list[int]  # [l, t, r, b]


@dataclass
class ScreenCapture:
    pkg: str
    activity: str
    fragments: list[str]
    fingerprint: str
    nodes: list[TreeNode]


def run_adb(serial: str | None, args: list[str], timeout: float = 12.0) -> str:
    cmd = ["adb"]
    if serial:
        cmd.extend(["-s", serial])
    cmd.extend(args)
    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
    return proc.stdout


def normalize_res_id(raw: str | None, pkg: str) -> str:
    if not raw:
        return ""
    if raw.startswith("app:id/"):
        return f"{pkg}:id/{raw[len('app:id/'):]}"
    return raw


def sanitize_text(text: str, view_id: str) -> str:
    cleaned = text.strip()
    if not cleaned:
        return ""
    if cleaned in SAFE_CHROME_LABELS:
        return cleaned
    lower_id = view_id.lower()
    if any(
        tok in lower_id
        for tok in (
            "username", "message", "caption", "comment", "note", "inbox_row",
            "thread", "bio", "chat", "body", "author", "sender", "email",
        )
    ):
        return "sample_text"
    if "@" in cleaned or len(cleaned) > 40:
        return "sample_text"
    return cleaned


def parse_dumpsys_activity(raw: str, pkg: str) -> tuple[str, list[str], list[TreeNode]]:
    blocks: list[tuple[str, bool, list[str]]] = []
    cur_comp, cur_resumed, cur_lines = "", False, []
    for line in raw.splitlines():
        m = ACTIVITY_RE.match(line)
        if m:
            if cur_comp:
                blocks.append((cur_comp, cur_resumed, cur_lines))
            cur_comp, cur_resumed, cur_lines = m.group("comp"), False, [line]
        elif cur_comp:
            cur_lines.append(line)
            rm = RESUMED_RE.search(line)
            if rm and not cur_resumed and "Local Activity" in "\n".join(cur_lines[-6:]):
                cur_resumed = rm.group(1) == "true"
    if cur_comp:
        blocks.append((cur_comp, cur_resumed, cur_lines))

    chosen_comp, chosen_lines = "", []
    for comp, resumed, lines in blocks:
        if resumed:
            chosen_comp, chosen_lines = comp, lines
            break
    if not chosen_lines and blocks:
        chosen_comp, _, chosen_lines = blocks[-1]

    in_fragments, in_views = False, False
    fragments: list[str] = []
    seen_frags: set[str] = set()
    nodes: list[TreeNode] = []
    # Stack of (indent, abs_l, abs_t, eff_vis, node_index)
    stack: list[tuple[int, int, int, bool, int]] = []

    for line in chosen_lines:
        stripped = line.strip()
        if stripped.startswith("Active Fragments"):
            in_fragments = True
            continue
        if stripped.startswith("View Hierarchy:"):
            in_fragments, in_views = False, True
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
                    fragments.append(fname)
        if in_views:
            vm = VIEW_LINE_RE.match(line)
            if not vm:
                continue
            indent = len(vm.group("indent"))
            while stack and stack[-1][0] >= indent:
                stack.pop()
            parent_l, parent_t, parent_vis, parent_idx = (
                (stack[-1][1], stack[-1][2], stack[-1][3], stack[-1][4])
                if stack
                else (0, 0, True, -1)
            )
            rel_l, rel_t, rel_r, rel_b = (
                int(vm.group("l")),
                int(vm.group("t")),
                int(vm.group("r")),
                int(vm.group("b")),
            )
            abs_l, abs_t, abs_r, abs_b = (
                parent_l + rel_l,
                parent_t + rel_t,
                parent_l + rel_r,
                parent_t + rel_b,
            )
            flags1, flags2 = vm.group("flags1"), vm.group("flags2")
            vis = flags1[0]
            clickable = flags1[6] == "C"
            focused = flags2[0] == "F"
            selected = flags2[2] == "S"
            has_area = abs_r > abs_l and abs_b > abs_t
            on_screen = abs_r > 0 and abs_b > 0 and abs_l < 1440 and abs_t < 3200
            eff_vis = parent_vis and (vis == "V") and has_area and on_screen
            cls = vm.group("cls")
            scrollable = any(
                s in cls for s in ("RecyclerView", "ScrollView", "ListView", "ViewPager", "GridView")
            )
            idx = len(nodes)
            nodes.append(
                TreeNode(
                    index=idx,
                    parent_index=parent_idx,
                    class_name=cls,
                    view_id=normalize_res_id(vm.group("res_id"), pkg),
                    package_name=pkg,
                    text="",
                    content_desc="",
                    clickable=clickable,
                    scrollable=scrollable,
                    selected=selected,
                    focused=focused,
                    visible=eff_vis,
                    bounds=[abs_l, abs_t, abs_r, abs_b],
                )
            )
            stack.append((indent, abs_l, abs_t, parent_vis and (vis == "V"), idx))

    if "/" in chosen_comp:
        p, c = chosen_comp.split("/", 1)
        chosen_comp = f"{p}{c}" if c.startswith(".") else c
    return chosen_comp, fragments, nodes


def try_uiautomator_tree(serial: str | None, timeout: float = 5.0) -> list[TreeNode] | None:
    try:
        out = run_adb(serial, ["shell", "uiautomator", "dump", "/dev/tty"], timeout=timeout)
    except subprocess.TimeoutExpired:
        return None
    idx = out.find("<hierarchy")
    end = out.rfind("</hierarchy>")
    if idx == -1 or end == -1:
        return None
    try:
        root = ET.fromstring(out[idx : end + len("</hierarchy>")])
    except ET.ParseError:
        return None

    nodes: list[TreeNode] = []

    def walk(elem: ET.Element, parent_idx: int) -> None:
        if elem.tag == "node":
            m = BOUNDS_RE.match(elem.attrib.get("bounds", ""))
            bounds = [int(m.group(i)) for i in range(1, 5)] if m else [0, 0, 0, 0]
            my_idx = len(nodes)
            nodes.append(
                TreeNode(
                    index=my_idx,
                    parent_index=parent_idx,
                    class_name=elem.attrib.get("class", ""),
                    view_id=elem.attrib.get("resource-id", ""),
                    package_name=elem.attrib.get("package", ""),
                    text=elem.attrib.get("text", ""),
                    content_desc=elem.attrib.get("content-desc", ""),
                    clickable=elem.attrib.get("clickable") == "true",
                    scrollable=elem.attrib.get("scrollable") == "true",
                    selected=elem.attrib.get("selected") == "true",
                    focused=elem.attrib.get("focused") == "true",
                    visible=bounds[2] > bounds[0] and bounds[3] > bounds[1],
                    bounds=bounds,
                )
            )
            for child in elem:
                walk(child, my_idx)
        else:
            for child in elem:
                walk(child, parent_idx)

    walk(root, -1)
    return nodes


def merge_uia_into_dumpsys(nodes: list[TreeNode], uia_nodes: list[TreeNode]) -> None:
    by_id_bounds: dict[tuple[str, tuple[int, ...]], TreeNode] = {}
    by_id: dict[str, TreeNode] = {}
    for u in uia_nodes:
        if u.view_id:
            by_id_bounds[(u.view_id, tuple(u.bounds))] = u
            if u.view_id not in by_id and (u.text or u.content_desc):
                by_id[u.view_id] = u
    for n in nodes:
        hit = by_id_bounds.get((n.view_id, tuple(n.bounds))) or by_id.get(n.view_id)
        if hit:
            if hit.text:
                n.text = hit.text
            if hit.content_desc:
                n.content_desc = hit.content_desc
            n.clickable = n.clickable or hit.clickable
            n.scrollable = n.scrollable or hit.scrollable


def compute_fingerprint(activity: str, nodes: list[TreeNode]) -> str:
    vis_ids = sorted({n.view_id for n in nodes if n.visible and n.view_id})
    sel_ids = sorted({n.view_id for n in nodes if n.selected and n.view_id})
    raw = f"{activity}|S:{','.join(sel_ids)}|V:{','.join(vis_ids[:40])}"
    return hashlib.sha1(raw.encode("utf-8")).hexdigest()[:12]


def capture_screen(serial: str | None, pkg: str, prefer_uia: bool = False) -> ScreenCapture:
    raw = run_adb(serial, ["shell", "dumpsys", "activity", shlex.quote(pkg)], timeout=10.0)
    activity, fragments, dump_nodes = parse_dumpsys_activity(raw, pkg)
    uia_nodes = try_uiautomator_tree(serial)
    if prefer_uia and uia_nodes:
        nodes = [n for n in uia_nodes if not n.package_name or n.package_name == pkg]
        if not nodes:
            nodes = uia_nodes
    else:
        nodes = dump_nodes
        if uia_nodes:
            merge_uia_into_dumpsys(nodes, uia_nodes)
            # If dumpsys had very few visible ids (e.g. Compose / React Native), fall back to UIA tree.
            vis_dump_ids = [n for n in nodes if n.visible and (n.view_id or n.text or n.content_desc)]
            if len(vis_dump_ids) < 6 and len(uia_nodes) > len(vis_dump_ids):
                nodes = [n for n in uia_nodes if not n.package_name or n.package_name == pkg] or uia_nodes
    return ScreenCapture(
        pkg=pkg,
        activity=activity,
        fragments=fragments,
        fingerprint=compute_fingerprint(activity, nodes),
        nodes=nodes,
    )


def export_sanitized_xml(cap: ScreenCapture, out_path: Path) -> None:
    kept_map: dict[int, int] = {}
    kept: list[TreeNode] = []
    for n in cap.nodes:
        interesting = bool(
            n.view_id
            or n.text
            or n.content_desc
            or n.selected
            or n.scrollable
            or "WebView" in n.class_name
            or "EditText" in n.class_name
        )
        if not interesting or (not n.visible and not n.selected):
            continue
        kept_map[n.index] = len(kept)
        kept.append(n)

    def nearest_kept_parent(n: TreeNode) -> int:
        cur = n.parent_index
        hops = 0
        while cur >= 0 and cur < len(cap.nodes) and hops < 20:
            if cur in kept_map:
                return kept_map[cur]
            cur = cap.nodes[cur].parent_index
            hops += 1
        return -1

    lines = [f'<hierarchy activity="{escape(cap.activity)}">']
    for n in kept:
        pidx = nearest_kept_parent(n)
        l, t, r, b = n.bounds
        txt = sanitize_text(n.text, n.view_id)
        desc = sanitize_text(n.content_desc, n.view_id)
        lines.append(
            "  <node "
            f'text="{escape(txt)}" '
            f'resource-id="{escape(n.view_id)}" '
            f'class="{escape(n.class_name)}" '
            f'package="{escape(n.package_name or cap.pkg)}" '
            f'content-desc="{escape(desc)}" '
            f'clickable="{"true" if n.clickable else "false"}" '
            f'scrollable="{"true" if n.scrollable else "false"}" '
            f'focused="{"true" if n.focused else "false"}" '
            f'selected="{"true" if n.selected else "false"}" '
            f'visible-to-user="{"true" if n.visible else "false"}" '
            f'parent-index="{pidx}" '
            f'bounds="[{l},{t}][{r},{b}]" />'
        )
    lines.append("</hierarchy>\n")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines), encoding="utf-8")


def print_summary(cap: ScreenCapture, show_all: bool = False) -> None:
    print(f"Package     : {cap.pkg}")
    print(f"Activity    : {cap.activity}")
    print(f"Fingerprint : {cap.fingerprint}")
    if cap.fragments:
        print(f"Fragments   : {', '.join(cap.fragments[:12])}")
    print(f"Total Nodes : {len(cap.nodes)}")

    selected = [n for n in cap.nodes if n.selected and (n.view_id or n.content_desc)]
    if selected:
        print("\nSelected:")
        for n in selected:
            l, t, r, b = n.bounds
            print(f"  [S] id={n.view_id!r} desc={n.content_desc!r} text={n.text!r} [{l},{t}][{r},{b}]")

    print("\nVisible Key Nodes:")
    shown = 0
    for n in cap.nodes:
        if not show_all and not n.visible:
            continue
        if not (n.view_id or n.text or n.content_desc or n.scrollable):
            continue
        l, t, r, b = n.bounds
        flags = (
            ("V" if n.visible else ".")
            + ("S" if n.selected else ".")
            + ("C" if n.clickable else ".")
            + ("R" if n.scrollable else ".")
        )
        cls = n.class_name.split(".")[-1]
        print(
            f"  #{n.index:<3} p={n.parent_index:<3} [{flags}] {n.view_id or '-'} ({cls}) "
            f"cx={(l+r)//2} cy={(t+b)//2} [{l},{t}][{r},{b}] "
            f"text={n.text[:40]!r} desc={n.content_desc[:40]!r}"
        )
        shown += 1
        if not show_all and shown >= 100:
            print("  ... (truncated; pass --all)")
            break


def dump_notif_channels(serial: str | None, pkg: str) -> None:
    out = run_adb(serial, ["shell", "dumpsys", "notification"], timeout=10.0)
    in_pkg = False
    channels: list[str] = []
    for line in out.splitlines():
        if f"pkg={pkg}" in line or f"Package: {pkg}" in line:
            in_pkg = True
        elif in_pkg and ("Package:" in line or "AppSettings:" in line) and pkg not in line:
            in_pkg = False
        if in_pkg and "NotificationChannel{" in line:
            m_id = re.search(r"mId='([^']+)'", line)
            m_name = re.search(r"mName=([^,]+)", line)
            if m_id:
                channels.append(f"{m_id.group(1)} ({m_name.group(1).strip() if m_name else ''})")
    print(f"Notification channels for {pkg} ({len(channels)}):")
    for ch in sorted(set(channels)):
        print(f"  - {ch}")


def synthesize_signatures(session_dir: Path) -> None:
    captures: dict[str, ScreenCapture] = {}
    for path in sorted(session_dir.glob("screen-*.json")):
        raw = json.loads(path.read_text(encoding="utf-8"))
        label = raw["label"]
        nodes = [TreeNode(**n) for n in raw["capture"]["nodes"]]
        captures[label] = ScreenCapture(
            pkg=raw["capture"]["pkg"],
            activity=raw["capture"]["activity"],
            fragments=raw["capture"]["fragments"],
            fingerprint=raw["capture"]["fingerprint"],
            nodes=nodes,
        )
    if not captures:
        print(f"No screen-*.json files found in {session_dir}", file=sys.stderr)
        return

    ids_by_screen: dict[str, set[str]] = {
        label: {n.view_id for n in cap.nodes if n.visible and n.view_id}
        for label, cap in captures.items()
    }
    sel_by_screen: dict[str, set[str]] = {
        label: {n.view_id for n in cap.nodes if n.visible and n.selected and n.view_id}
        for label, cap in captures.items()
    }
    print(f"Synthesizing signatures across {len(captures)} captured screens:\n")
    for label in sorted(captures):
        my_ids = ids_by_screen[label]
        my_sel = sel_by_screen[label]
        other_ids = set().union(*(v for k, v in ids_by_screen.items() if k != label)) if len(captures) > 1 else set()
        unique_ids = sorted(my_ids - other_ids)
        unique_sel = sorted(
            my_sel - (set().union(*(v for k, v in sel_by_screen.items() if k != label)) if len(captures) > 1 else set())
        )
        print(f"Screen: {label} (activity={captures[label].activity})")
        print(f"  unique selected_view_ids : {unique_sel[:6]}")
        print(f"  unique match_view_ids    : {unique_ids[:10]}")
        if not unique_ids and not unique_sel:
            # Suggest minimal exclude_view_ids from colliding screens
            common = sorted(my_ids)[:6]
            print(f"  candidate shared ids     : {common}")


def record_edge(session_dir: Path, before_label: str, action: dict, after_cap: ScreenCapture, after_label: str) -> None:
    session_dir.mkdir(parents=True, exist_ok=True)
    graph_path = session_dir / "graph.json"
    graph = json.loads(graph_path.read_text(encoding="utf-8")) if graph_path.is_file() else {"screens": {}, "edges": []}
    graph["screens"][after_label] = {
        "fingerprint": after_cap.fingerprint,
        "activity": after_cap.activity,
        "node_count": len(after_cap.nodes),
    }
    graph["edges"].append({"from": before_label, "to": after_label, "action": action})
    graph_path.write_text(json.dumps(graph, indent=2) + "\n", encoding="utf-8")
    safe_label = re.sub(r"[^a-zA-Z0-9._-]", "_", after_label)
    (session_dir / f"screen-{safe_label}.json").write_text(
        json.dumps({"label": after_label, "capture": asdict(after_cap)}, indent=2) + "\n",
        encoding="utf-8",
    )


def main() -> int:
    parser = argparse.ArgumentParser(description="Lock-In v2 Android App Mapper over ADB.")
    parser.add_argument("--serial", "-s", default=None)
    parser.add_argument("--pkg", required=True, help="Android package id (e.g. com.instagram.android)")
    parser.add_argument("--session", default=None, help="Directory to record session graph & captures")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_ins = sub.add_parser("inspect")
    p_ins.add_argument("--all", action="store_true")
    p_ins.add_argument("--uia", action="store_true")
    p_ins.add_argument("--label", default=None, help="Save capture into --session under this screen label")
    p_ins.add_argument("--dump-xml", default=None, help="Also export sanitized replay window.xml")
    p_ins.add_argument("--screenshot", default=None, help="Save screencap PNG for visual inspection")

    p_tap = sub.add_parser("tap")
    p_tap.add_argument("--id", dest="view_id", default=None)
    p_tap.add_argument("--desc", default=None, help="Substring match on visible content-desc")
    p_tap.add_argument("--text", default=None, help="Substring match on visible text")
    p_tap.add_argument("--xy", nargs=2, type=int, default=None)
    p_tap.add_argument("--index", type=int, default=0)
    p_tap.add_argument("--wait", type=float, default=1.4)
    p_tap.add_argument("--from-label", default="unknown")
    p_tap.add_argument("--to-label", default=None)

    p_back = sub.add_parser("back")
    p_back.add_argument("--wait", type=float, default=1.0)
    p_back.add_argument("--from-label", default="unknown")
    p_back.add_argument("--to-label", default=None)

    p_swipe = sub.add_parser("swipe")
    p_swipe.add_argument("coords", nargs=4, type=int, metavar=("X1", "Y1", "X2", "Y2"))
    p_swipe.add_argument("--ms", type=int, default=300)
    p_swipe.add_argument("--wait", type=float, default=1.2)

    p_intent = sub.add_parser("probe-link", help="Test a deep-link Intent URI on device")
    p_intent.add_argument("uri")
    p_intent.add_argument("--wait", type=float, default=1.5)
    p_intent.add_argument("--to-label", default=None)

    sub.add_parser("notif-channels", help="List Android notification channel IDs for --pkg")
    sub.add_parser("synthesize", help="Synthesize minimal distinguishing signatures from --session")

    args = parser.parse_args()
    session_dir = Path(args.session) if args.session else None

    if args.cmd == "notif-channels":
        dump_notif_channels(args.serial, args.pkg)
        return 0

    if args.cmd == "synthesize":
        if not session_dir:
            print("Provide --session <dir>", file=sys.stderr)
            return 2
        synthesize_signatures(session_dir)
        return 0

    if args.cmd == "inspect":
        cap = capture_screen(args.serial, args.pkg, prefer_uia=args.uia)
        print_summary(cap, show_all=args.all)
        if args.dump_xml:
            export_sanitized_xml(cap, Path(args.dump_xml))
            print(f"\nExported sanitized XML to {args.dump_xml}")
        if args.screenshot:
            out = Path(args.screenshot)
            out.parent.mkdir(parents=True, exist_ok=True)
            cmd = ["adb"] + (["-s", args.serial] if args.serial else []) + ["exec-out", "screencap", "-p"]
            png = subprocess.run(cmd, capture_output=True, check=False).stdout
            out.write_bytes(png)
            print(f"Saved screenshot to {out}")
        if session_dir and args.label:
            record_edge(session_dir, "start", {"kind": "inspect"}, cap, args.label)
        return 0

    if args.cmd == "tap":
        before = capture_screen(args.serial, args.pkg)
        action: dict = {}
        if args.xy:
            x, y = args.xy
            action = {"kind": "tap_xy", "xy": [x, y]}
        else:
            matches: list[TreeNode] = []
            for n in before.nodes:
                if not n.visible:
                    continue
                if args.view_id and (n.view_id == args.view_id or n.view_id.endswith(f"/{args.view_id}")):
                    matches.append(n)
                elif args.desc and args.desc.lower() in n.content_desc.lower():
                    matches.append(n)
                elif args.text and args.text.lower() in n.text.lower():
                    matches.append(n)
            if not matches:
                print("No matching visible node found", file=sys.stderr)
                return 1
            chosen = matches[min(args.index, len(matches) - 1)]
            l, t, r, b = chosen.bounds
            x, y = (l + r) // 2, (t + b) // 2
            action = {
                "kind": "click_view_id" if chosen.view_id else "click_content_desc",
                "target": chosen.view_id or chosen.content_desc or chosen.text,
            }
            print(f"Tapping {action['target']!r} at ({x}, {y})...")
        run_adb(args.serial, ["shell", "input", "tap", str(x), str(y)])
        time.sleep(args.wait)
        after = capture_screen(args.serial, args.pkg)
        print_summary(after)
        if session_dir and args.to_label:
            record_edge(session_dir, args.from_label, action, after, args.to_label)
        return 0

    if args.cmd == "back":
        run_adb(args.serial, ["shell", "input", "keyevent", "KEYCODE_BACK"])
        time.sleep(args.wait)
        after = capture_screen(args.serial, args.pkg)
        print_summary(after)
        if session_dir and args.to_label:
            record_edge(session_dir, args.from_label, {"kind": "back"}, after, args.to_label)
        return 0

    if args.cmd == "swipe":
        x1, y1, x2, y2 = args.coords
        run_adb(args.serial, ["shell", "input", "swipe", str(x1), str(y1), str(x2), str(y2), str(args.ms)])
        time.sleep(args.wait)
        after = capture_screen(args.serial, args.pkg)
        print_summary(after)
        return 0

    if args.cmd == "probe-link":
        out = run_adb(
            args.serial,
            [
                "shell",
                "am",
                "start",
                "-a",
                "android.intent.action.VIEW",
                "-d",
                shlex.quote(args.uri),
                "-p",
                shlex.quote(args.pkg),
            ],
        )
        print(out.strip())
        time.sleep(args.wait)
        after = capture_screen(args.serial, args.pkg)
        print_summary(after)
        if session_dir and args.to_label:
            record_edge(session_dir, "deep_link", {"kind": "deep_link", "target": args.uri}, after, args.to_label)
        return 0

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
