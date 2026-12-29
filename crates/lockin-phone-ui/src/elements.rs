//! Tree-aware matching and hide/scroll-nudge resolution for [`InlineElementPattern`].
//!
//! Inline elements (Reels tab, Home Feed Reels card, `YouTube` Shorts shelf, etc.) emit
//! selector kind `"element"` so page-level allowlists (`"surface"`) never falsely trip
//! on UI chrome visible inside an allowed screen.

use lockin_proto::builtin::v1::InlineElementPattern;

use crate::ScreenNode;

/// Selector kind emitted by [`InlineElementPattern`] rules.
pub const ELEMENT_KIND: &str = "element";

/// Resolved hide rectangles and optional scroll-nudge container for matched inline elements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementHidePlan {
    pub hide_rects: Vec<(i32, i32, i32, i32)>,
    pub nudge_scroll: bool,
    pub nudge_scroll_container: Option<(i32, i32, i32, i32)>,
}

/// Returns all [`InlineElementPattern`]s currently visible on `nodes`.
#[must_use]
pub fn matched_elements<'a>(
    nodes: &[ScreenNode],
    matched_surface_keys: &[String],
    elements: &'a [InlineElementPattern],
) -> Vec<&'a InlineElementPattern> {
    elements
        .iter()
        .filter(|element| {
            !element.key.is_empty()
                && surface_scope_ok(element, matched_surface_keys)
                && !trigger_indices(nodes, element).is_empty()
        })
        .collect()
}

/// Computes hide rectangles and optional scroll-nudge container for selected inline elements.
#[must_use]
pub fn resolve_element_hide_plan(
    nodes: &[ScreenNode],
    matched_surface_keys: &[String],
    elements: &[InlineElementPattern],
    selected_keys: &[&str],
) -> ElementHidePlan {
    let mut plan = ElementHidePlan::default();
    let has_meta = has_visibility_meta(nodes);

    for element in elements {
        if element.key.is_empty()
            || !selected_keys.contains(&element.key.as_str())
            || !surface_scope_ok(element, matched_surface_keys)
        {
            continue;
        }
        let triggers = trigger_indices(nodes, element);
        if triggers.is_empty() {
            continue;
        }
        for idx in triggers {
            let target_idx = resolve_container_index(nodes, idx, element);
            let Some(rect) = valid_bounds(&nodes[target_idx], has_meta) else {
                continue;
            };
            if !plan.hide_rects.contains(&rect) {
                plan.hide_rects.push(rect);
            }
            if element.nudge_scroll {
                plan.nudge_scroll = true;
                if plan.nudge_scroll_container.is_none() {
                    plan.nudge_scroll_container =
                        find_scrollable_ancestor_bounds(nodes, target_idx, has_meta);
                }
            }
        }
    }
    plan
}

fn surface_scope_ok(element: &InlineElementPattern, matched_surface_keys: &[String]) -> bool {
    element.required_surface_keys.is_empty()
        || element
            .required_surface_keys
            .iter()
            .any(|req| matched_surface_keys.contains(req))
}

fn trigger_indices(nodes: &[ScreenNode], element: &InlineElementPattern) -> Vec<usize> {
    let has_id = element.match_view_ids.iter().any(|id| !id.is_empty());
    let has_text = element.match_text.iter().any(|phrase| !phrase.is_empty());
    if !has_id && !has_text {
        return Vec::new();
    }
    let has_meta = has_visibility_meta(nodes);

    let mut hits = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        if !is_active(node, has_meta) {
            continue;
        }
        let id_ok = !has_id
            || element
                .match_view_ids
                .iter()
                .any(|id| !id.is_empty() && id == &node.view_id);
        let text_ok = !has_text
            || element
                .match_text
                .iter()
                .filter(|phrase| !phrase.is_empty())
                .all(|phrase| {
                    contains_ascii_ci(&node.text, phrase)
                        || contains_ascii_ci(&node.content_desc, phrase)
                });
        if id_ok && text_ok {
            hits.push(idx);
        }
    }

    // If both match_view_ids and match_text are set, allow them to match different nodes
    // sharing a common enclosing ancestor (for example a Reels header TextView inside a card).
    if hits.is_empty() && has_id && has_text {
        let text_nodes: Vec<usize> = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                is_active(node, has_meta)
                    && element
                        .match_text
                        .iter()
                        .filter(|phrase| !phrase.is_empty())
                        .all(|phrase| {
                            contains_ascii_ci(&node.text, phrase)
                                || contains_ascii_ci(&node.content_desc, phrase)
                        })
            })
            .map(|(idx, _)| idx)
            .collect();
        let has_matching_id_node = nodes.iter().any(|node| {
            is_active(node, has_meta)
                && element
                    .match_view_ids
                    .iter()
                    .any(|id| !id.is_empty() && id == &node.view_id)
        });
        if has_matching_id_node {
            hits.extend(text_nodes);
        }
    }
    hits
}

fn resolve_container_index(
    nodes: &[ScreenNode],
    start_idx: usize,
    element: &InlineElementPattern,
) -> usize {
    let want_id = element.ancestor_view_ids.iter().any(|id| !id.is_empty());
    let want_cls = element
        .ancestor_class_names
        .iter()
        .any(|cls| !cls.is_empty());
    let want_height = element.min_height > 0 || element.max_height > 0;
    if !want_id && !want_cls && !want_height {
        return start_idx;
    }

    let mut cursor = Some(start_idx);
    let mut hops = 0usize;
    while let Some(idx) = cursor {
        if hops > 16 {
            break;
        }
        let node = &nodes[idx];
        let id_ok = !want_id
            || element
                .ancestor_view_ids
                .iter()
                .any(|id| !id.is_empty() && id == &node.view_id);
        let cls_ok = !want_cls
            || element
                .ancestor_class_names
                .iter()
                .any(|cls| !cls.is_empty() && node.class_name.contains(cls.as_str()));
        let height_ok = !want_height
            || node.bounds.is_some_and(|(_, top, _, bottom)| {
                let h = bottom - top;
                (element.min_height <= 0 || h >= element.min_height)
                    && (element.max_height <= 0 || h <= element.max_height)
            });
        if id_ok && cls_ok && height_ok {
            return idx;
        }
        cursor = node.parent_index.filter(|&p| p < nodes.len() && p != idx);
        hops += 1;
    }
    start_idx
}

fn find_scrollable_ancestor_bounds(
    nodes: &[ScreenNode],
    start_idx: usize,
    has_meta: bool,
) -> Option<(i32, i32, i32, i32)> {
    let mut cursor = nodes[start_idx]
        .parent_index
        .filter(|&p| p < nodes.len() && p != start_idx);
    let mut hops = 0usize;
    while let Some(idx) = cursor {
        if hops > 24 {
            break;
        }
        let node = &nodes[idx];
        if node.scrollable
            && let Some(rect) = valid_bounds(node, has_meta)
        {
            return Some(rect);
        }
        cursor = node.parent_index.filter(|&p| p < nodes.len() && p != idx);
        hops += 1;
    }
    None
}

fn has_visibility_meta(nodes: &[ScreenNode]) -> bool {
    nodes
        .iter()
        .any(|node| node.visible_to_user || node.bounds.is_some())
}

fn is_active(node: &ScreenNode, has_meta: bool) -> bool {
    if !has_meta {
        return true;
    }
    if !node.visible_to_user {
        return false;
    }
    match node.bounds {
        Some((l, t, r, b)) => r > l && b > t,
        None => true,
    }
}

fn valid_bounds(node: &ScreenNode, has_meta: bool) -> Option<(i32, i32, i32, i32)> {
    if has_meta && !node.visible_to_user {
        return None;
    }
    let rect @ (l, t, r, b) = node.bounds?;
    if r > l && b > t { Some(rect) } else { None }
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.is_empty() {
        return false;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_enclosing_card_and_scrollable_container_via_parent_index() {
        let nodes = vec![
            ScreenNode {
                view_id: "com.google.android.youtube:id/results".to_owned(),
                class_name: "androidx.recyclerview.widget.RecyclerView".to_owned(),
                visible_to_user: true,
                scrollable: true,
                bounds: Some((0, 200, 1080, 2200)),
                parent_index: None,
                ..ScreenNode::default()
            },
            ScreenNode {
                view_id: "com.google.android.youtube:id/reel_shelf".to_owned(),
                class_name: "android.widget.LinearLayout".to_owned(),
                visible_to_user: true,
                bounds: Some((0, 600, 1080, 1400)),
                parent_index: Some(0),
                ..ScreenNode::default()
            },
            ScreenNode {
                text: "Shorts".to_owned(),
                class_name: "android.widget.TextView".to_owned(),
                visible_to_user: true,
                bounds: Some((40, 620, 240, 680)),
                parent_index: Some(1),
                ..ScreenNode::default()
            },
        ];

        let element = InlineElementPattern {
            key: "shorts_shelf".to_owned(),
            required_surface_keys: vec!["home".to_owned()],
            match_text: vec!["Shorts".to_owned()],
            ancestor_view_ids: vec!["com.google.android.youtube:id/reel_shelf".to_owned()],
            nudge_scroll: true,
            ..InlineElementPattern::default()
        };

        let matched =
            matched_elements(&nodes, &["home".to_owned()], std::slice::from_ref(&element));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].key, "shorts_shelf");

        let plan =
            resolve_element_hide_plan(&nodes, &["home".to_owned()], &[element], &["shorts_shelf"]);
        assert_eq!(plan.hide_rects, vec![(0, 600, 1080, 1400)]);
        assert!(plan.nudge_scroll);
        assert_eq!(plan.nudge_scroll_container, Some((0, 200, 1080, 2200)));
    }
}
