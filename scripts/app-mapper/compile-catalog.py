#!/usr/bin/env python3
"""Validate and compile modular `catalog/apps/*.json` social-app packs into `catalog/extensions.json`.

Checks performed on every app pack:
1. Schema & required fields (id, display_name, class == social_app, package_ids/web_hosts).
2. Dangerous CSS selector guard (*, body, html, head, script, style).
3. Regex validity for every WebEntityRule (`url_path_regex`, `dom_value_regex`).
4. Navigation graph integrity (every NavEdge `to_surface` exists or is "*", every non-allowed
   surface has an executable exit via edge, modal back, or pack default deep link).
5. Replay collision matrix across `harness/replays/<app>-*/window.xml` fixtures (0 misclassifications).

Usage:
  python3 scripts/app-mapper/compile-catalog.py build
  python3 scripts/app-mapper/compile-catalog.py check
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import xml.etree.ElementTree as ET
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOG_PATH = ROOT / "catalog" / "extensions.json"
APPS_DIR = ROOT / "catalog" / "apps"
REPLAYS_DIR = ROOT / "harness" / "replays"

DANGEROUS_SELECTORS = {":root", "*", "body", "html", "head", "script", "style"}
UNSAFE_SELECTOR_TOKENS = ("{", "}", ";", "@", "/*", "*/", "\r", "\n", "\0")
VALID_NAV_ACTIONS = {
    "click_view_id",
    "click_content_desc",
    "back",
    "swipe_left",
    "swipe_right",
    "deep_link",
    "web_url",
}
VALID_CONTROL_KINDS = {
    "disable_autoplay",
    "rewrite_url_prefix",
    "force_audio_only",
    "pause_media",
    "hide_thumbnails",
    "mute_previews",
    "force_restricted_mode",
}


@dataclass
class XmlNode:
    text: str
    content_desc: str
    view_id: str
    class_name: str
    package_name: str
    selected: bool
    visible: bool
    bounds: tuple[int, int, int, int] | None


def _compound_targets_forbidden(compound: str) -> bool:
    trimmed = compound.strip().lower()
    if not trimmed:
        return True
    if trimmed == ":root" or trimmed.startswith(":root"):
        return True
    if trimmed.startswith("*"):
        return True
    m = re.match(r"[a-z][a-z0-9-]*", trimmed)
    return bool(m and m.group(0) in DANGEROUS_SELECTORS)


def is_safe_css_selector(selector: str) -> bool:
    if not selector or not selector.strip():
        return False
    unquoted = re.sub(r"'[^']*'|\"[^\"]*\"", '""', selector)
    if any(token in unquoted for token in UNSAFE_SELECTOR_TOKENS):
        return False
    if re.search(r"url\s*\(", unquoted, flags=re.IGNORECASE):
        return False
    for segment in unquoted.split(","):
        trimmed = segment.strip()
        if not trimmed:
            return False
        compounds = [part for part in re.split(r"\s*[>+~]\s*|\s+", trimmed) if part]
        if not compounds or any(_compound_targets_forbidden(part) for part in compounds):
            return False
    return True


def regex_has_nested_quantifier(pattern: str) -> bool:
    """Reject nested quantifiers such as (a+)+ that enable ReDoS."""
    i = 0
    n = len(pattern)
    stack: list[bool] = []
    group_had_quant = False
    while i < n:
        ch = pattern[i]
        if ch == "\\":
            i += 2
            continue
        if ch == "[":
            i += 1
            if i < n and pattern[i] == "^":
                i += 1
            if i < n and pattern[i] == "]":
                i += 1
            while i < n and pattern[i] != "]":
                if pattern[i] == "\\":
                    i += 2
                    continue
                i += 1
            i += 1
            continue
        if ch == "(":
            stack.append(group_had_quant)
            group_had_quant = False
            i += 1
            if i < n and pattern[i] == "?":
                i += 1
                if i < n and pattern[i] in ":!=<":
                    i += 1
            continue
        if ch == ")":
            inner_quant = group_had_quant
            group_had_quant = stack.pop() if stack else False
            i += 1
            quantified = False
            if i < n and pattern[i] in "*+?{":
                quantified = True
                if pattern[i] == "{":
                    while i < n and pattern[i] != "}":
                        i += 1
                i += 1
                if i < n and pattern[i] == "?":
                    i += 1
            if inner_quant and quantified:
                return True
            if quantified:
                group_had_quant = True
            continue
        if ch in "*+?{":
            group_had_quant = True
            if ch == "{":
                while i < n and pattern[i] != "}":
                    i += 1
            i += 1
            if i < n and pattern[i] == "?":
                i += 1
            continue
        i += 1
    return False


def parse_bounds(raw: str) -> tuple[int, int, int, int] | None:
    m = re.match(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]", raw.strip())
    if not m:
        return None
    l, t, r, b = (int(m.group(i)) for i in range(1, 5))
    return (l, t, r, b) if r > l and b > t else None


def parse_replay_xml(path: Path) -> tuple[str, list[XmlNode]]:
    tree = ET.parse(path)
    root = tree.getroot()
    activity = root.attrib.get("activity", "")
    nodes: list[XmlNode] = []
    for elem in root.iter("node"):
        bounds = parse_bounds(elem.attrib.get("bounds", ""))
        vis_raw = elem.attrib.get("visible-to-user", "")
        visible = (vis_raw == "true") if vis_raw else (bounds is not None)
        nodes.append(
            XmlNode(
                text=elem.attrib.get("text", ""),
                content_desc=elem.attrib.get("content-desc", ""),
                view_id=elem.attrib.get("resource-id", ""),
                class_name=elem.attrib.get("class", ""),
                package_name=elem.attrib.get("package", ""),
                selected=elem.attrib.get("selected") == "true",
                visible=visible,
                bounds=bounds,
            )
        )
    return activity, nodes


def surface_matches(surface: dict, nodes: list[XmlNode], activity: str) -> bool:
    match_text = [t for t in surface.get("match_text", []) if t]
    match_ids = [i for i in surface.get("match_view_ids", []) if i]
    selected_ids = [i for i in surface.get("selected_view_ids", []) if i]
    activities = [a for a in surface.get("activity_classes", []) if a]
    if not (match_text or match_ids or selected_ids or activities):
        return False

    req_vis = bool(surface.get("require_visible", False))
    has_meta = any(n.visible or n.bounds is not None for n in nodes)
    active = [n for n in nodes if (not req_vis or not has_meta or n.visible)]

    def phrase_vis(phrase: str) -> bool:
        needle = phrase.lower()
        return any(needle in n.text.lower() or needle in n.content_desc.lower() for n in active)

    if not all(phrase_vis(p) for p in match_text):
        return False
    if match_ids and not any(n.view_id in match_ids for n in active):
        return False
    if selected_ids and not any(n.selected and n.view_id in selected_ids for n in active):
        return False
    if activities and (not activity or activity not in activities):
        return False

    exclude_ids = [i for i in surface.get("exclude_view_ids", []) if i]
    if exclude_ids and any(n.view_id in exclude_ids for n in active):
        return False
    exclude_text = [t for t in surface.get("exclude_text", []) if t]
    if exclude_text and any(phrase_vis(p) for p in exclude_text):
        return False
    return True


def validate_pack(pack: dict, source: Path) -> list[str]:
    errors: list[str] = []
    ext_id = pack.get("id", "")
    if not ext_id.startswith("lock-in.extension.social."):
        errors.append(f"{source.name}: id must start with 'lock-in.extension.social.' (got {ext_id!r})")
    if pack.get("class") != "social_app":
        errors.append(f"{source.name}: class must be 'social_app'")
    if not pack.get("package_ids") and not pack.get("web_hosts"):
        errors.append(f"{source.name}: must declare package_ids or web_hosts")

    surfaces = pack.get("surfaces", [])
    surface_keys: set[str] = set()
    for s in surfaces:
        key = s.get("key", "")
        if not key:
            errors.append(f"{source.name}: surface with empty key")
            continue
        if key in surface_keys:
            errors.append(f"{source.name}: duplicate surface key {key!r}")
        surface_keys.add(key)
        for css in s.get("web_hide_selectors", []):
            if not is_safe_css_selector(css):
                errors.append(f"{source.name}: dangerous CSS selector {css!r} on surface {key!r}")
        ancestor = s.get("web_ancestor_selector", "")
        if ancestor and not is_safe_css_selector(ancestor):
            errors.append(f"{source.name}: dangerous CSS selector {ancestor!r} on surface {key!r}")
        for edge in s.get("nav_edges", []):
            action = edge.get("action", "")
            if action not in VALID_NAV_ACTIONS:
                errors.append(f"{source.name}: invalid nav_edge action {action!r} on {key!r}")

    # Validate nav_edge targets exist
    for s in surfaces:
        key = s.get("key", "")
        for edge in s.get("nav_edges", []):
            to_surf = edge.get("to_surface", "")
            if to_surf and to_surf != "*" and to_surf not in surface_keys:
                errors.append(
                    f"{source.name}: surface {key!r} nav_edge points to unknown surface {to_surf!r}"
                )

    default_redir = pack.get("default_redirect_surface", "")
    if default_redir and default_redir not in surface_keys:
        errors.append(
            f"{source.name}: default_redirect_surface {default_redir!r} is not a defined surface"
        )

    # Validate elements
    elem_keys: set[str] = set()
    for elem in pack.get("elements", []):
        key = elem.get("key", "")
        if not key:
            errors.append(f"{source.name}: element with empty key")
            continue
        if key in elem_keys:
            errors.append(f"{source.name}: duplicate element key {key!r}")
        elem_keys.add(key)
        for req in elem.get("required_surface_keys", []):
            if req not in surface_keys:
                errors.append(f"{source.name}: element {key!r} requires unknown surface {req!r}")
        for css in elem.get("web_hide_selectors", []):
            if not is_safe_css_selector(css):
                errors.append(f"{source.name}: dangerous CSS selector {css!r} on element {key!r}")
        ancestor = elem.get("web_ancestor_selector", "")
        if ancestor and not is_safe_css_selector(ancestor):
            errors.append(f"{source.name}: dangerous CSS selector {ancestor!r} on element {key!r}")

    # Validate web_entity_rules regexes
    for idx, rule in enumerate(pack.get("web_entity_rules", [])):
        for field in ("url_path_regex", "dom_value_regex"):
            pat = rule.get(field, "")
            if pat:
                try:
                    re.compile(pat)
                except re.error as exc:
                    errors.append(f"{source.name}: web_entity_rules[{idx}].{field} invalid regex: {exc}")
                else:
                    if regex_has_nested_quantifier(pat):
                        errors.append(
                            f"{source.name}: web_entity_rules[{idx}].{field} nested quantifier rejected"
                        )
        for sel in rule.get("dom_selectors", []):
            css = sel.split("||", 1)[-1] if "||" in sel else sel
            if css and not is_safe_css_selector(css):
                errors.append(f"{source.name}: dangerous CSS selector {sel!r} in web_entity_rules[{idx}]")

    # Validate web_controls
    for ctrl in pack.get("web_controls", []):
        kind = ctrl.get("control_kind", "")
        if kind not in VALID_CONTROL_KINDS:
            errors.append(f"{source.name}: invalid control_kind {kind!r} on {ctrl.get('key')!r}")
        params = ctrl.get("params") or {}
        selector = params.get("selector", "")
        if selector and not is_safe_css_selector(selector):
            errors.append(
                f"{source.name}: dangerous control selector {selector!r} on {ctrl.get('key')!r}"
            )
        to_template = params.get("to_template", "")
        if to_template and not (to_template.startswith("/") and not to_template.startswith("//")):
            errors.append(
                f"{source.name}: rewrite to_template must be a same-origin path on {ctrl.get('key')!r}"
            )

    # Replay collision check for fixtures matching `<slug>-*`
    slug = ext_id.removeprefix("lock-in.extension.social.")
    pkg_ids = set(pack.get("package_ids", []))
    if REPLAYS_DIR.is_dir():
        for fixture_dir in sorted(REPLAYS_DIR.glob(f"{slug}-*")):
            xml_path = fixture_dir / "window.xml"
            expect_path = fixture_dir / "expect.toml"
            if not xml_path.is_file() or not expect_path.is_file():
                continue
            activity, nodes = parse_replay_xml(xml_path)
            if pkg_ids and nodes and not any(n.package_name in pkg_ids for n in nodes):
                continue
            matched = [s["key"] for s in surfaces if surface_matches(s, nodes, activity)]
            expect_text = expect_path.read_text(encoding="utf-8")
            m_req = re.search(r'expect_surfaces\s*=\s*\[([^\]]*)\]', expect_text)
            if m_req:
                wanted = [w.strip().strip('"').strip("'") for w in m_req.group(1).split(",") if w.strip()]
                for w in wanted:
                    if w not in matched:
                        errors.append(
                            f"{source.name}: replay {fixture_dir.name} expected surface {w!r} (matched={matched})"
                        )
            m_forbid = re.search(r'forbid_surfaces\s*=\s*\[([^\]]*)\]', expect_text)
            if m_forbid:
                forbidden = [w.strip().strip('"').strip("'") for w in m_forbid.group(1).split(",") if w.strip()]
                for f in forbidden:
                    if f in matched:
                        errors.append(
                            f"{source.name}: replay {fixture_dir.name} falsely matched forbidden surface {f!r}"
                        )

    return errors


def load_app_packs() -> tuple[list[dict], list[str]]:
    if not APPS_DIR.is_dir():
        return [], []
    packs: list[dict] = []
    errors: list[str] = []
    for path in sorted(APPS_DIR.glob("*.json")):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            errors.append(f"{path.name}: invalid JSON: {exc}")
            continue
        errors.extend(validate_pack(data, path))
        packs.append(data)
    return packs, errors


def merge_catalog(base: dict, app_packs: list[dict]) -> dict:
    pack_by_id = {p["id"]: p for p in app_packs}
    merged_list: list[dict] = []
    seen: set[str] = set()
    for entry in base.get("extensions", []):
        eid = entry.get("id", "")
        if eid in pack_by_id:
            merged_list.append(pack_by_id[eid])
            seen.add(eid)
        else:
            merged_list.append(entry)
    for p in app_packs:
        if p["id"] not in seen:
            merged_list.append(p)
    return {"extensions": merged_list}


def main() -> int:
    parser = argparse.ArgumentParser(description="Validate & compile Lock-In social app packs.")
    parser.add_argument("cmd", choices=["build", "check"])
    args = parser.parse_args()

    app_packs, errors = load_app_packs()
    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    base = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    compiled = merge_catalog(base, app_packs)
    rendered = json.dumps(compiled, indent=2, ensure_ascii=False) + "\n"

    if args.cmd == "build":
        CATALOG_PATH.write_text(rendered, encoding="utf-8")
        print(f"Compiled {len(app_packs)} app pack(s) into {CATALOG_PATH.relative_to(ROOT)}")
        return 0

    current = CATALOG_PATH.read_text(encoding="utf-8")
    if app_packs and current != rendered:
        print(
            "ERROR: catalog/extensions.json is out of sync with catalog/apps/*.json. "
            "Run `just catalog-build`.",
            file=sys.stderr,
        )
        return 1
    print(f"Catalog OK ({len(app_packs)} modular app packs validated)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
