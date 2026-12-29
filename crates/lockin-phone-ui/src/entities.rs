//! Parameterized entity extraction, row-level element hiding, and push notification matching.

use lockin_proto::builtin::v1::{
    EntityExtractor, NotificationRulePattern, RowHideRule, WebEntityRule,
};
use lockin_proto::extension::v1::{ExtensionClass, ExtensionPack, SelectorRef};
use lockin_proto::policy::v1::{Flow, NotificationSnapshot};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use regex::Regex;

use crate::{APP_KIND, APPS_EXTENSION, ScreenNode, host_matches_any};

/// Extracts `(selector_kind, normalized_key)` pairs from visible header nodes while matching
/// surfaces are active.
#[must_use]
pub fn extract_entities(
    nodes: &[ScreenNode],
    matched_surface_keys: &[String],
    extractors: &[EntityExtractor],
) -> Vec<(String, String)> {
    let active = active_nodes(nodes);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for extractor in extractors {
        if extractor.selector_kind.is_empty() {
            continue;
        }
        if !extractor.required_surface_keys.is_empty()
            && !extractor
                .required_surface_keys
                .iter()
                .any(|key| matched_surface_keys.contains(key))
        {
            continue;
        }
        for node in &active {
            if !extractor
                .view_ids
                .iter()
                .any(|id| !id.is_empty() && id == &node.view_id)
            {
                continue;
            }
            push_entity(&mut out, &mut seen, extractor, &node.text);
            if extractor.read_content_desc {
                push_entity(&mut out, &mut seen, extractor, &node.content_desc);
            }
        }
    }
    out
}

/// Declarative URL-path entity extraction driven by [`WebEntityRule`] patterns.
///
/// Works for any app pack (Instagram, `YouTube`, Discord, etc.) without app-specific hardcoding.
/// DOM-only rules (where `url_path_regex` is empty) are evaluated by the browser content script;
/// if `emit_unknown_on_surface` is set and a required surface matched without an extracted value,
/// emits `"__unknown__"` so allowlists fail closed.
#[must_use]
pub fn extract_web_entities_from_rules(
    urls: &[(String, String)],
    matched_surface_keys: &[String],
    rules: &[WebEntityRule],
    extension_id: &str,
) -> Vec<SelectorRef> {
    let mut out = Vec::new();
    for rule in rules {
        if rule.selector_kind.is_empty() {
            continue;
        }
        let surface_ok = rule.required_surface_keys.is_empty()
            || rule
                .required_surface_keys
                .iter()
                .any(|req| matched_surface_keys.contains(req));
        if !surface_ok {
            continue;
        }
        let matching_urls: Vec<&(String, String)> = urls
            .iter()
            .filter(|(host, _)| rule.hosts.is_empty() || host_matches_any(host, &rule.hosts))
            .collect();
        if matching_urls.is_empty() {
            continue;
        }

        let before = out.len();
        if !rule.url_path_regex.is_empty()
            && let Ok(re) = Regex::new(&rule.url_path_regex)
        {
            let group_idx = usize::try_from(rule.capture_group).unwrap_or(1).max(1);
            for (_, path) in &matching_urls {
                if let Some(caps) = re.captures(path)
                    && let Some(matched) = caps.get(group_idx).or_else(|| caps.get(1))
                {
                    let value = normalize_entity(matched.as_str(), &rule.strip_prefix);
                    if !value.is_empty()
                        && !rule
                            .ignore_values
                            .iter()
                            .any(|ignored| ignored.eq_ignore_ascii_case(&value))
                    {
                        push_ref(&mut out, extension_id, &rule.selector_kind, &value);
                    }
                }
            }
        }
        if out.len() == before && rule.emit_unknown_on_surface && rule.dom_selectors.is_empty() {
            push_ref(
                &mut out,
                extension_id,
                &rule.selector_kind,
                crate::UNKNOWN_SURFACE,
            );
        }
    }
    out
}

/// Extracts web URL entities (`profile`, `story_author`) for legacy packs without `web_entity_rules`.
#[must_use]
pub fn extract_web_entities(urls: &[(String, String)], extension_id: &str) -> Vec<SelectorRef> {
    const RESERVED: &[&str] = &[
        "",
        "reels",
        "reel",
        "explore",
        "direct",
        "stories",
        "accounts",
        "p",
        "tv",
        "create",
        "about",
        "legal",
        "developer",
        "directory",
    ];
    let mut out = Vec::new();
    for (host, path) in urls {
        let host = host.strip_prefix("www.").unwrap_or(host);
        if host != "instagram.com" && !host.ends_with(".instagram.com") {
            continue;
        }
        let segments: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segments.is_empty() {
            continue;
        }
        if segments[0].eq_ignore_ascii_case("stories") {
            if let Some(author) = segments.get(1) {
                let key = normalize_entity(author, "@");
                if !key.is_empty() && !key.eq_ignore_ascii_case("highlights") {
                    push_ref(&mut out, extension_id, "story_author", &key);
                }
            }
            continue;
        }
        let first = segments[0].to_ascii_lowercase();
        if !RESERVED.contains(&first.as_str()) {
            let key = normalize_entity(segments[0], "@");
            if !key.is_empty() {
                push_ref(&mut out, extension_id, "profile", &key);
            }
        }
    }
    out
}

/// Computes `(left, top, right, bottom)` screen rectangles for individual list rows to hide
/// under a `HideSurface` flow (for example disallowed DM inbox rows or non-follow-request rows
/// in Notifications).
#[must_use]
pub fn matching_row_hide_rects(
    nodes: &[ScreenNode],
    rule: &RowHideRule,
    flow: &Flow,
    extension_id: &str,
) -> Vec<(i32, i32, i32, i32)> {
    let active = active_nodes(nodes);
    let min_top = if rule.after_anchor_text.is_empty() {
        i32::MIN
    } else {
        let Some(anchor_bottom) = active
            .iter()
            .filter(|node| {
                contains_ascii_ci(&node.text, &rule.after_anchor_text)
                    || contains_ascii_ci(&node.content_desc, &rule.after_anchor_text)
            })
            .filter_map(|node| node.bounds.map(|(_, _, _, bottom)| bottom))
            .max()
        else {
            return Vec::new();
        };
        anchor_bottom
    };

    let row_rects = candidate_row_rects(&active, rule, min_top);
    if row_rects.is_empty() {
        return Vec::new();
    }

    let keep_active = !rule.keep_text_contains.is_empty()
        && (rule.keep_when_surface_excepted.is_empty()
            || flow.exceptions.iter().any(|ex| {
                ex.extension_id == extension_id
                    && ex.kind == "surface"
                    && ex.key == rule.keep_when_surface_excepted
            }));

    let allowed_entities = entity_keys(&flow.exceptions, extension_id, &rule.entity_kind);
    let blocked_entities = entity_keys(&flow.selects, extension_id, &rule.entity_kind);
    let parent_surface_selected = flow.selects.iter().any(|sel| {
        sel.extension_id == extension_id && sel.kind == "surface" && sel.key == rule.surface_key
    });

    let mut hide = Vec::new();
    for rect in row_rects {
        let snippets = texts_inside_rect(&active, rect);
        if keep_active
            && snippets.iter().any(|text| {
                rule.keep_text_contains
                    .iter()
                    .any(|phrase| contains_ascii_ci(text, phrase))
            })
        {
            continue;
        }
        if !rule.entity_kind.is_empty() {
            if !blocked_entities.is_empty() && !parent_surface_selected {
                if !snippets_match_any(&snippets, &blocked_entities) {
                    continue;
                }
            } else if !allowed_entities.is_empty()
                && snippets_match_any(&snippets, &allowed_entities)
            {
                continue;
            }
        }
        if !hide.contains(&rect) {
            hide.push(rect);
        }
    }
    hide
}

/// Builds all [`SelectorRef`]s for an Android status-bar notification snapshot.
///
/// Always includes the `lockin.builtin.apps` `app` selector so existing package-wide notification
/// blocking stays intact, then adds `notif_category` and `notif_sender` selectors from any enabled
/// extension pack whose `package_ids` contain `snapshot.package_name`.
#[must_use]
pub fn notification_selectors(
    bundle: &PolicyBundle,
    snapshot: &NotificationSnapshot,
) -> Vec<SelectorRef> {
    let mut selectors = vec![SelectorRef {
        extension_id: APPS_EXTENSION.to_owned(),
        kind: APP_KIND.to_owned(),
        key: snapshot.package_name.clone(),
        ..SelectorRef::default()
    }];
    let combined_text = format!("{} {} {}", snapshot.title, snapshot.text, snapshot.sub_text);

    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if !matches!(
            manifest.extension_class(),
            ExtensionClass::SocialApp | ExtensionClass::Browser | ExtensionClass::App
        ) {
            continue;
        }
        let Ok(pack) = ExtensionPack::decode(installed.config.as_slice()) else {
            continue;
        };
        if !pack
            .package_ids
            .iter()
            .any(|pkg| pkg == &snapshot.package_name)
        {
            continue;
        }
        let matched = match_notification_patterns(
            &pack.notification_patterns,
            &snapshot.channel_id,
            &combined_text,
        );
        let mut extract_sender = false;
        for pattern in matched {
            if !pattern.category_key.is_empty() {
                push_ref(
                    &mut selectors,
                    &manifest.id,
                    "notif_category",
                    &pattern.category_key,
                );
            }
            if pattern.extract_sender {
                extract_sender = true;
            }
        }
        if extract_sender {
            for sender in extract_notification_senders(snapshot) {
                push_ref(&mut selectors, &manifest.id, "notif_sender", &sender);
            }
        }
    }
    selectors
}

fn match_notification_patterns<'a>(
    patterns: &'a [NotificationRulePattern],
    channel_id: &str,
    combined_text: &str,
) -> Vec<&'a NotificationRulePattern> {
    let by_channel: Vec<&NotificationRulePattern> = patterns
        .iter()
        .filter(|pattern| {
            !channel_id.is_empty()
                && pattern
                    .channel_ids
                    .iter()
                    .any(|cid| cid.eq_ignore_ascii_case(channel_id))
        })
        .collect();
    if !by_channel.is_empty() {
        return by_channel;
    }
    patterns
        .iter()
        .filter(|pattern| {
            !pattern.text_contains.is_empty()
                && pattern
                    .text_contains
                    .iter()
                    .any(|phrase| contains_ascii_ci(combined_text, phrase))
        })
        .collect()
}

fn extract_notification_senders(snapshot: &NotificationSnapshot) -> Vec<String> {
    let mut senders = Vec::new();
    let mut add = |raw: &str| {
        let cleaned = normalize_entity(raw, "@");
        if !cleaned.is_empty()
            && !cleaned.eq_ignore_ascii_case("instagram")
            && !senders
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&cleaned))
        {
            senders.push(cleaned);
        }
    };
    if !snapshot.conversation_title.trim().is_empty() {
        add(&snapshot.conversation_title);
    }
    let title = snapshot.title.trim();
    if !title.is_empty() {
        // Instagram titles can be "Mom" or "Mom (@mom_handle)" or "Group: Alice".
        if let Some((head, tail)) = title.split_once(':') {
            add(head);
            add(tail);
        } else {
            add(title);
        }
    }
    // Leading token of text when structured like "alice requested to follow you" or "alice: hi".
    let text = snapshot.text.trim();
    if let Some((prefix, _)) = text.split_once(':') {
        if prefix.split_whitespace().count() <= 3 {
            add(prefix);
        }
    } else if let Some(first_word) = text.split_whitespace().next()
        && first_word.len() >= 2
        && first_word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '@')
    {
        add(first_word);
    }
    senders
}

fn candidate_row_rects(
    active: &[&ScreenNode],
    rule: &RowHideRule,
    min_top: i32,
) -> Vec<(i32, i32, i32, i32)> {
    let mut rects = Vec::new();
    if !rule.row_view_ids.is_empty() {
        for node in active {
            if !rule
                .row_view_ids
                .iter()
                .any(|id| !id.is_empty() && id == &node.view_id)
            {
                continue;
            }
            let Some(rect @ (left, top, right, bottom)) = node.bounds else {
                continue;
            };
            if top < min_top || right <= left || bottom <= top {
                continue;
            }
            if !rects.contains(&rect) {
                rects.push(rect);
            }
        }
        return rects;
    }

    let max_width = active
        .iter()
        .filter_map(|node| node.bounds.map(|(l, _, r, _)| r - l))
        .max()
        .unwrap_or(1080)
        .max(1);
    let min_h = if rule.min_height > 0 {
        rule.min_height
    } else {
        100
    };
    let max_h = if rule.max_height > 0 {
        rule.max_height
    } else {
        280
    };
    let min_w = (max_width * 85) / 100;

    for node in active {
        let Some(rect @ (left, top, right, bottom)) = node.bounds else {
            continue;
        };
        let width = right - left;
        let height = bottom - top;
        if top < min_top || width < min_w || height < min_h || height > max_h {
            continue;
        }
        if !rects.iter().any(|&(el, et, er, eb)| {
            (et - top).abs() <= 8
                && (eb - bottom).abs() <= 8
                && (el - left).abs() <= 8
                && (er - right).abs() <= 8
        }) {
            rects.push(rect);
        }
    }
    rects
}

fn texts_inside_rect(active: &[&ScreenNode], rect: (i32, i32, i32, i32)) -> Vec<String> {
    let (rl, rt, rr, rb) = rect;
    let mut out = Vec::new();
    for node in active {
        let Some((l, t, r, b)) = node.bounds else {
            continue;
        };
        if r <= l || b <= t {
            continue;
        }
        let cx = l + (r - l) / 2;
        let cy = t + (b - t) / 2;
        if cx < rl || cx > rr || cy < rt || cy > rb {
            continue;
        }
        if !node.text.trim().is_empty() {
            out.push(node.text.clone());
        }
        if !node.content_desc.trim().is_empty() {
            out.push(node.content_desc.clone());
        }
    }
    out
}

fn entity_keys(selectors: &[SelectorRef], extension_id: &str, kind: &str) -> Vec<String> {
    if kind.is_empty() {
        return Vec::new();
    }
    selectors
        .iter()
        .filter(|sel| sel.extension_id == extension_id && sel.kind == kind)
        .map(|sel| normalize_entity(&sel.key, "@").to_ascii_lowercase())
        .filter(|key| !key.is_empty())
        .collect()
}

fn snippets_match_any(snippets: &[String], entities: &[String]) -> bool {
    snippets.iter().any(|snippet| {
        let cleaned = normalize_entity(snippet, "@").to_ascii_lowercase();
        if cleaned.is_empty() {
            return false;
        }
        entities.iter().any(|entity| {
            cleaned == *entity
                || cleaned
                    .strip_prefix(entity.as_str())
                    .is_some_and(|rest| rest.starts_with(',') || rest.starts_with(':'))
        })
    })
}

fn push_entity(
    out: &mut Vec<(String, String)>,
    seen: &mut Vec<(String, String)>,
    extractor: &EntityExtractor,
    raw: &str,
) {
    let value = normalize_entity(raw, &extractor.strip_prefix);
    if value.is_empty() {
        return;
    }
    if extractor
        .ignore_values
        .iter()
        .any(|ignored| ignored.eq_ignore_ascii_case(&value))
    {
        return;
    }
    let key = (extractor.selector_kind.clone(), value.to_ascii_lowercase());
    if !seen.contains(&key) {
        seen.push(key);
        out.push((extractor.selector_kind.clone(), value));
    }
}

fn push_ref(out: &mut Vec<SelectorRef>, extension_id: &str, kind: &str, key: &str) {
    if out.iter().any(|existing| {
        existing.extension_id == extension_id
            && existing.kind == kind
            && existing.key.eq_ignore_ascii_case(key)
    }) {
        return;
    }
    out.push(SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    });
}

fn normalize_entity(raw: &str, strip_prefix: &str) -> String {
    let trimmed =
        raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{00a0}' || c == '\u{200b}');
    let stripped = if strip_prefix.is_empty() {
        trimmed
    } else {
        trimmed.strip_prefix(strip_prefix).unwrap_or(trimmed)
    };
    stripped
        .trim_matches(|c: char| c.is_whitespace() || c == '\u{00a0}' || c == '\u{200b}')
        .to_owned()
}

fn active_nodes(nodes: &[ScreenNode]) -> Vec<&ScreenNode> {
    let has_meta = nodes
        .iter()
        .any(|node| node.visible_to_user || node.bounds.is_some());
    if !has_meta {
        return nodes.iter().collect();
    }
    nodes
        .iter()
        .filter(|node| {
            node.visible_to_user
                && match node.bounds {
                    Some((left, top, right, bottom)) => right > left && bottom > top,
                    None => true,
                }
        })
        .collect()
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}
