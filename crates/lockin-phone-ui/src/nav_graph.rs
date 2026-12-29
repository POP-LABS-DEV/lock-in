//! Navigation-graph shortest-path router for in-app redirects and fail-closed allowlists.
//!
//! Given the currently matched surface(s) and desired allowed/target surface(s) inside an
//! [`ExtensionPack`], computes an ordered sequence of executable [`NavStep`]s preferring:
//! 1. A directly visible 1-hop clickable transition to a target surface.
//! 2. The lowest-cost BFS path over declared [`NavEdge`] transitions.
//! 3. Target surface deep-link URIs and modal `BACK` fallbacks.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use lockin_proto::builtin::v1::{GuardedSurfacePattern, NavActionKind, NavEdge};
use lockin_proto::extension::v1::ExtensionPack;
use lockin_proto::policy::v1::NavStep;

use crate::ScreenNode;

/// Sentinel surface key emitted when inside a pack's app/host but no known screen matched.
pub const UNKNOWN_SURFACE: &str = "__unknown__";

/// Navigation plan computed for a single window evaluation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavPlan {
    pub nav_steps: Vec<NavStep>,
    pub redirect_view_ids: Vec<String>,
    pub redirect_back: bool,
    pub active_surface_key: String,
    pub target_surface_key: String,
}

/// Computes the next in-app navigation step(s) from `active_surfaces` toward `target_surfaces`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn plan_navigation(
    pack: &ExtensionPack,
    active_surfaces: &[String],
    target_surfaces: &[String],
    nodes: &[ScreenNode],
) -> NavPlan {
    let targets = resolve_targets(pack, target_surfaces);
    let primary_active = pick_primary_active(pack, active_surfaces);
    let mut plan = NavPlan {
        active_surface_key: primary_active.clone(),
        target_surface_key: targets.first().cloned().unwrap_or_default(),
        ..NavPlan::default()
    };
    if targets.is_empty() {
        return plan;
    }

    // 1. Direct visible 1-hop click to any allowed target surface.
    for target_key in &targets {
        if let Some(target_surface) = find_surface(pack, target_key)
            && let Some(step) = visible_direct_click_for_surface(target_surface, nodes)
        {
            push_step(&mut plan, step);
        }
    }

    // 2. Active surface's direct outgoing edges that land straight on a target surface.
    for active_key in active_surfaces {
        if let Some(surface) = find_surface(pack, active_key) {
            for edge in &surface.nav_edges {
                if targets.contains(&edge.to_surface) && edge_is_executable(edge, nodes) {
                    push_step(&mut plan, step_from_edge(edge));
                }
            }
        }
    }

    // 3. Dijkstra/BFS shortest path from active surface(s) to nearest target surface.
    if let Some(first_edge) = shortest_path_first_edge(pack, active_surfaces, &targets, nodes) {
        push_step(&mut plan, step_from_edge(&first_edge));
    }

    // 4. Legacy surface redirect hints + modal BACK fallback.
    let target_fallback = plan.target_surface_key.clone();
    for active_key in active_surfaces {
        if let Some(surface) = find_surface(pack, active_key) {
            for id in &surface.redirect_view_ids {
                if !id.is_empty() && view_id_visible(nodes, id) {
                    push_step(
                        &mut plan,
                        NavStep {
                            action: i32::from(NavActionKind::ClickViewId),
                            target: id.clone(),
                            to_surface: target_fallback.clone(),
                        },
                    );
                }
            }
            if surface.is_modal || surface.redirect_back {
                push_step(
                    &mut plan,
                    NavStep {
                        action: i32::from(NavActionKind::Back),
                        target: String::new(),
                        to_surface: "*".to_owned(),
                    },
                );
            }
        }
    }

    // 5. Target deep-link URIs (1-hop jump out of deep stacks or unmapped screens).
    for target_key in &targets {
        if let Some(target_surface) = find_surface(pack, target_key) {
            for uri in &target_surface.deep_link_uris {
                if !uri.is_empty() {
                    push_step(
                        &mut plan,
                        NavStep {
                            action: i32::from(NavActionKind::DeepLink),
                            target: uri.clone(),
                            to_surface: target_key.clone(),
                        },
                    );
                }
            }
        }
    }

    // 6. Unmapped screen fallback: try BACK after any visible target click / deep link.
    if active_surfaces.is_empty() || active_surfaces.iter().any(|k| k == UNKNOWN_SURFACE) {
        push_step(
            &mut plan,
            NavStep {
                action: i32::from(NavActionKind::Back),
                target: String::new(),
                to_surface: "*".to_owned(),
            },
        );
    }

    // 7. Keep legacy redirect_view_ids populated with non-visible target fallbacks if nothing else.
    if plan.redirect_view_ids.is_empty() {
        for target_key in &targets {
            if let Some(target_surface) = find_surface(pack, target_key) {
                for id in target_surface
                    .selected_view_ids
                    .iter()
                    .chain(&target_surface.hide_view_ids)
                {
                    if !id.is_empty() && !plan.redirect_view_ids.contains(id) {
                        plan.redirect_view_ids.push(id.clone());
                    }
                }
            }
        }
        for active_key in active_surfaces {
            if let Some(surface) = find_surface(pack, active_key) {
                for id in &surface.redirect_view_ids {
                    if !id.is_empty() && !plan.redirect_view_ids.contains(id) {
                        plan.redirect_view_ids.push(id.clone());
                    }
                }
            }
        }
    }

    plan
}

fn resolve_targets(pack: &ExtensionPack, requested: &[String]) -> Vec<String> {
    let mut targets = Vec::new();
    for key in requested {
        if !key.is_empty() && key != UNKNOWN_SURFACE && !targets.contains(key) {
            targets.push(key.clone());
        }
    }
    if !pack.default_redirect_surface.is_empty()
        && !targets.contains(&pack.default_redirect_surface)
    {
        targets.push(pack.default_redirect_surface.clone());
    }
    targets
}

fn pick_primary_active(pack: &ExtensionPack, active_surfaces: &[String]) -> String {
    // Prefer a modal surface as primary active state since it is topmost on screen.
    for key in active_surfaces {
        if find_surface(pack, key).is_some_and(|s| s.is_modal) {
            return key.clone();
        }
    }
    active_surfaces
        .first()
        .cloned()
        .unwrap_or_else(|| UNKNOWN_SURFACE.to_owned())
}

fn shortest_path_first_edge(
    pack: &ExtensionPack,
    active_surfaces: &[String],
    targets: &[String],
    nodes: &[ScreenNode],
) -> Option<NavEdge> {
    let mut dist: HashMap<&str, i32> = HashMap::new();
    let mut first_hop: HashMap<&str, NavEdge> = HashMap::new();
    let mut heap: BinaryHeap<(Reverse<i32>, &str)> = BinaryHeap::new();

    for start in active_surfaces {
        let Some(surface) = find_surface(pack, start) else {
            continue;
        };
        for edge in &surface.nav_edges {
            if edge.to_surface.is_empty() || edge.to_surface == "*" {
                continue;
            }
            if !edge_is_executable(edge, nodes) {
                continue;
            }
            let weight = edge.cost.max(1);
            let next = edge.to_surface.as_str();
            if dist.get(next).is_none_or(|&best| weight < best) {
                dist.insert(next, weight);
                first_hop.insert(next, edge.clone());
                heap.push((Reverse(weight), next));
            }
        }
    }

    while let Some((Reverse(cost), cur)) = heap.pop() {
        if dist.get(cur).is_some_and(|&best| cost > best) {
            continue;
        }
        if targets.iter().any(|t| t == cur) {
            return first_hop.get(cur).cloned();
        }
        let Some(surface) = find_surface(pack, cur) else {
            continue;
        };
        let Some(origin_edge) = first_hop.get(cur).cloned() else {
            continue;
        };
        for edge in &surface.nav_edges {
            if edge.to_surface.is_empty() || edge.to_surface == "*" {
                continue;
            }
            let next_cost = cost.saturating_add(edge.cost.max(1));
            let next = edge.to_surface.as_str();
            if dist.get(next).is_none_or(|&best| next_cost < best) {
                dist.insert(next, next_cost);
                first_hop.insert(next, origin_edge.clone());
                heap.push((Reverse(next_cost), next));
            }
        }
    }
    None
}

fn visible_direct_click_for_surface(
    target_surface: &GuardedSurfacePattern,
    nodes: &[ScreenNode],
) -> Option<NavStep> {
    for id in target_surface
        .selected_view_ids
        .iter()
        .chain(&target_surface.hide_view_ids)
    {
        if !id.is_empty() && view_id_visible(nodes, id) {
            return Some(NavStep {
                action: i32::from(NavActionKind::ClickViewId),
                target: id.clone(),
                to_surface: target_surface.key.clone(),
            });
        }
    }
    None
}

fn edge_is_executable(edge: &NavEdge, nodes: &[ScreenNode]) -> bool {
    match edge.action() {
        NavActionKind::ClickViewId => {
            !edge.target.is_empty() && view_id_visible(nodes, &edge.target)
        }
        NavActionKind::ClickContentDesc => {
            !edge.target.is_empty() && content_desc_visible(nodes, &edge.target)
        }
        NavActionKind::Back
        | NavActionKind::SwipeLeft
        | NavActionKind::SwipeRight
        | NavActionKind::DeepLink => true,
        NavActionKind::WebUrl | NavActionKind::Unspecified => false,
    }
}

fn step_from_edge(edge: &NavEdge) -> NavStep {
    NavStep {
        action: edge.action,
        target: edge.target.clone(),
        to_surface: edge.to_surface.clone(),
    }
}

fn push_step(plan: &mut NavPlan, step: NavStep) {
    let dup = plan
        .nav_steps
        .iter()
        .any(|existing| existing.action == step.action && existing.target == step.target);
    if dup {
        return;
    }
    if step.action == i32::from(NavActionKind::ClickViewId)
        && !step.target.is_empty()
        && !plan.redirect_view_ids.contains(&step.target)
    {
        plan.redirect_view_ids.push(step.target.clone());
    }
    if step.action == i32::from(NavActionKind::Back) {
        plan.redirect_back = true;
    }
    plan.nav_steps.push(step);
}

fn find_surface<'a>(pack: &'a ExtensionPack, key: &str) -> Option<&'a GuardedSurfacePattern> {
    pack.surfaces.iter().find(|s| s.key == key)
}

fn view_id_visible(nodes: &[ScreenNode], view_id: &str) -> bool {
    let has_meta = nodes
        .iter()
        .any(|n| n.visible_to_user || n.bounds.is_some());
    nodes
        .iter()
        .any(|node| node.view_id == view_id && (!has_meta || node.visible_to_user))
}

fn content_desc_visible(nodes: &[ScreenNode], desc: &str) -> bool {
    let has_meta = nodes
        .iter()
        .any(|n| n.visible_to_user || n.bounds.is_some());
    let needle = desc.to_ascii_lowercase();
    nodes.iter().any(|node| {
        (!has_meta || node.visible_to_user)
            && node.content_desc.to_ascii_lowercase().contains(&needle)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pack() -> ExtensionPack {
        ExtensionPack {
            default_redirect_surface: "direct_inbox".to_owned(),
            surfaces: vec![
                GuardedSurfacePattern {
                    key: "comments".to_owned(),
                    is_modal: true,
                    nav_edges: vec![NavEdge {
                        to_surface: "home_feed".to_owned(),
                        action: i32::from(NavActionKind::Back),
                        cost: 1,
                        ..NavEdge::default()
                    }],
                    ..GuardedSurfacePattern::default()
                },
                GuardedSurfacePattern {
                    key: "home_feed".to_owned(),
                    nav_edges: vec![NavEdge {
                        to_surface: "direct_inbox".to_owned(),
                        action: i32::from(NavActionKind::ClickViewId),
                        target: "com.instagram.android:id/direct_tab".to_owned(),
                        cost: 1,
                    }],
                    ..GuardedSurfacePattern::default()
                },
                GuardedSurfacePattern {
                    key: "direct_inbox".to_owned(),
                    selected_view_ids: vec!["com.instagram.android:id/direct_tab".to_owned()],
                    deep_link_uris: vec!["instagram://direct-inbox".to_owned()],
                    ..GuardedSurfacePattern::default()
                },
            ],
            ..ExtensionPack::default()
        }
    }

    #[test]
    fn routes_multi_hop_from_modal_back_and_falls_back_to_deep_link() {
        let pack = sample_pack();
        // On comments modal, direct_tab is not visible on screen.
        let nodes = vec![ScreenNode {
            view_id: "com.instagram.android:id/comment_overswipe_dismiss_container".to_owned(),
            visible_to_user: true,
            ..ScreenNode::default()
        }];
        let plan = plan_navigation(
            &pack,
            &["comments".to_owned()],
            &["direct_inbox".to_owned()],
            &nodes,
        );
        assert_eq!(plan.active_surface_key, "comments");
        assert!(plan.redirect_back);
        assert_eq!(plan.nav_steps[0].action, i32::from(NavActionKind::Back));
        assert!(
            plan.nav_steps
                .iter()
                .any(|s| s.action == i32::from(NavActionKind::DeepLink)
                    && s.target == "instagram://direct-inbox")
        );
    }

    #[test]
    fn prefers_direct_visible_tab_click_over_back_or_deep_link() {
        let pack = sample_pack();
        let nodes = vec![ScreenNode {
            view_id: "com.instagram.android:id/direct_tab".to_owned(),
            visible_to_user: true,
            ..ScreenNode::default()
        }];
        let plan = plan_navigation(
            &pack,
            &["home_feed".to_owned()],
            &["direct_inbox".to_owned()],
            &nodes,
        );
        assert_eq!(
            plan.nav_steps[0].action,
            i32::from(NavActionKind::ClickViewId)
        );
        assert_eq!(
            plan.nav_steps[0].target,
            "com.instagram.android:id/direct_tab"
        );
    }

    #[test]
    fn unknown_surface_tries_visible_tab_then_deep_link_and_back() {
        let pack = sample_pack();
        let plan = plan_navigation(&pack, &[UNKNOWN_SURFACE.to_owned()], &[], &[]);
        assert_eq!(plan.target_surface_key, "direct_inbox");
        assert!(plan.redirect_back);
        assert!(
            plan.nav_steps
                .iter()
                .any(|s| s.action == i32::from(NavActionKind::DeepLink))
        );
    }
}
