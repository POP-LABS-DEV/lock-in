//! Selectors a user pack adds to one foreground window.
//!
//! The matcher does not read [`ExtensionClass`]. This function only decides which
//! [`SelectorRef`]s to emit. A site list is chosen on the rule, so these packs emit
//! nothing here. The default membership callback is false.

use prost::Message;

use lockin_proto::builtin::v1::GuardedSurfacePattern;
use lockin_proto::extension::v1::{ExtensionClass, ExtensionPack, SelectorRef};
use lockin_proto::policy::v1::{ScreenRect, SelectMode, SurfaceActionPlan, Verdict, response_step};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{
    ELEMENT_KIND, ScreenNode, UNKNOWN_SURFACE, extract_entities, extract_web_entities,
    extract_web_entities_from_rules, host_matches_any, matched_elements, matched_surfaces,
    matching_hide_rects, matching_row_hide_rects, parse_url_host_and_path, plan_navigation,
    resolve_element_hide_plan, urls_from_screen, web_prefix_matches,
};

const PACK_CONFIG: &str = "lockin.extension.v1.ExtensionPack";

/// Selectors for installed browser and social-app packs.
///
/// A site-list pack, a free-media pack, and an app-class pack emit nothing. The list a rule
/// blocks is stored on the rule. Disabled packs are skipped. Empty surfaces emit nothing.
#[must_use]
pub fn pack_selectors(
    bundle: &PolicyBundle,
    package: &str,
    activity: &str,
    nodes: &[ScreenNode],
    _host: &str,
    _membership: impl Fn(&str, &str) -> bool,
    _media_types: &[String],
) -> Vec<SelectorRef> {
    let mut selectors = Vec::new();
    let urls = urls_from_screen(nodes);
    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if manifest.config_type != PACK_CONFIG && installed.config.is_empty() {
            continue;
        }
        match manifest.extension_class() {
            ExtensionClass::Browser | ExtensionClass::SocialApp => {
                let Ok(pack) = ExtensionPack::decode(installed.config.as_slice()) else {
                    continue;
                };
                let Some(kind) = manifest
                    .selectors
                    .iter()
                    .find(|spec| !spec.kind.is_empty())
                    .map(|spec| spec.kind.clone())
                else {
                    continue;
                };
                let mut keys = Vec::new();
                let in_native_pkg = pack.package_ids.iter().any(|id| id == package);
                if in_native_pkg {
                    for key in matched_surfaces(nodes, activity, &pack.surfaces) {
                        if !keys.contains(&key) {
                            keys.push(key);
                        }
                    }
                }
                let in_web_host = !urls.is_empty()
                    && !pack.web_hosts.is_empty()
                    && urls
                        .iter()
                        .any(|(u_host, _)| host_matches_any(u_host, &pack.web_hosts));
                if !urls.is_empty() {
                    for surface in &pack.surfaces {
                        if !surface.web_path_prefixes.is_empty()
                            && web_prefix_matches(&urls, &surface.web_path_prefixes)
                            && !keys.contains(&surface.key)
                        {
                            keys.push(surface.key.clone());
                        }
                    }
                }
                // Fail-closed sentinel for allowlist flows when inside a SocialApp's package or
                // canonical web host but no mapped screen matched.
                if manifest.extension_class() == ExtensionClass::SocialApp
                    && (in_native_pkg || in_web_host)
                    && keys.is_empty()
                {
                    keys.push(UNKNOWN_SURFACE.to_owned());
                }
                for key in &keys {
                    selectors.push(reference(&manifest.id, &kind, key));
                }
                if in_native_pkg && !pack.elements.is_empty() {
                    for element in matched_elements(nodes, &keys, &pack.elements) {
                        selectors.push(reference(&manifest.id, ELEMENT_KIND, &element.key));
                    }
                }
                if in_native_pkg && !pack.entity_extractors.is_empty() {
                    for (entity_kind, entity_key) in
                        extract_entities(nodes, &keys, &pack.entity_extractors)
                    {
                        selectors.push(reference(&manifest.id, &entity_kind, &entity_key));
                    }
                }
                if !urls.is_empty() && manifest.extension_class() == ExtensionClass::SocialApp {
                    if pack.web_entity_rules.is_empty() {
                        selectors.extend(extract_web_entities(&urls, &manifest.id));
                    } else {
                        selectors.extend(extract_web_entities_from_rules(
                            &urls,
                            &keys,
                            &pack.web_entity_rules,
                            &manifest.id,
                        ));
                    }
                }
            }
            ExtensionClass::SiteList
            | ExtensionClass::FreeMedia
            | ExtensionClass::App
            | ExtensionClass::ExternalCompanion
            | ExtensionClass::Unspecified => {}
        }
    }
    selectors
}

/// Computes the native Android actuator plan (hide bounds or in-app redirect targets) for a
/// `HideSurface` or same-app `Redirect` verdict.
#[must_use]
pub fn resolve_surface_action(
    bundle: &PolicyBundle,
    package: &str,
    activity: &str,
    nodes: &[ScreenNode],
    verdict: &Verdict,
) -> SurfaceActionPlan {
    let Some(action) = verdict.step.as_ref().and_then(|step| step.action.as_ref()) else {
        return SurfaceActionPlan::default();
    };
    let packs = active_packs_for_package(bundle, package);
    if packs.is_empty() {
        return SurfaceActionPlan::default();
    }
    match action {
        response_step::Action::HideSurface(_) => {
            resolve_hide_surface(bundle, activity, nodes, verdict, &packs)
        }
        response_step::Action::Redirect(redirect) => resolve_in_app_redirect(
            bundle,
            activity,
            nodes,
            verdict,
            redirect.target.as_ref(),
            &packs,
        ),
        _ => SurfaceActionPlan::default(),
    }
}

fn active_packs_for_package(bundle: &PolicyBundle, package: &str) -> Vec<(String, ExtensionPack)> {
    let mut out = Vec::new();
    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if !matches!(
            manifest.extension_class(),
            ExtensionClass::Browser | ExtensionClass::SocialApp
        ) {
            continue;
        }
        let Ok(pack) = ExtensionPack::decode(installed.config.as_slice()) else {
            continue;
        };
        if pack.package_ids.iter().any(|id| id == package) {
            out.push((manifest.id.clone(), pack));
        }
    }
    out
}

fn find_surface<'a>(
    packs: &'a [(String, ExtensionPack)],
    extension_id: &str,
    key: &str,
) -> Option<&'a GuardedSurfacePattern> {
    packs.iter().find_map(|(id, pack)| {
        if id == extension_id {
            pack.surfaces.iter().find(|surface| surface.key == key)
        } else {
            None
        }
    })
}

#[allow(clippy::too_many_lines)]
fn resolve_hide_surface(
    bundle: &PolicyBundle,
    activity: &str,
    nodes: &[ScreenNode],
    verdict: &Verdict,
    packs: &[(String, ExtensionPack)],
) -> SurfaceActionPlan {
    let mut flow_ids = vec![verdict.flow_id.as_str()];
    for id in &verdict.contributing_flow_ids {
        if !flow_ids.contains(&id.as_str()) {
            flow_ids.push(id.as_str());
        }
    }
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut surface_key = String::new();
    let mut nudge_scroll = false;
    let mut nudge_scroll_container: Option<(i32, i32, i32, i32)> = None;
    for flow in &bundle.flows {
        if !flow.enabled || !flow_ids.contains(&flow.id.as_str()) {
            continue;
        }
        let has_hide_step = flow.respond.as_ref().is_some_and(|ladder| {
            ladder
                .steps
                .iter()
                .any(|step| matches!(step.action, Some(response_step::Action::HideSurface(_))))
        });
        if !has_hide_step {
            continue;
        }
        for selector in &flow.selects {
            let Some(surface) = find_surface(packs, &selector.extension_id, &selector.key) else {
                continue;
            };
            let matched = matched_surfaces(nodes, activity, std::slice::from_ref(surface));
            if matched.is_empty() {
                continue;
            }
            if surface_key.is_empty() {
                surface_key.clone_from(&surface.key);
            }
            let has_row_rule = packs.iter().any(|(id, pack)| {
                id == &selector.extension_id
                    && pack
                        .row_hide_rules
                        .iter()
                        .any(|rule| rule.surface_key == surface.key)
            });
            let target_ids = if !surface.hide_view_ids.is_empty() {
                surface.hide_view_ids.as_slice()
            } else if has_row_rule {
                &[]
            } else {
                surface.match_view_ids.as_slice()
            };
            for rect in matching_hide_rects(nodes, target_ids, surface.require_visible) {
                if !rects.contains(&rect) {
                    rects.push(rect);
                }
            }
        }
        for (ext_id, pack) in packs {
            let active_keys = matched_surfaces(nodes, activity, &pack.surfaces);
            if !pack.elements.is_empty() {
                let selected_element_keys: Vec<&str> = flow
                    .selects
                    .iter()
                    .filter(|sel| {
                        sel.extension_id == *ext_id
                            && (sel.kind == ELEMENT_KIND || sel.kind == "surface")
                    })
                    .filter_map(|sel| {
                        if sel.kind == ELEMENT_KIND {
                            Some(sel.key.as_str())
                        } else {
                            pack.elements
                                .iter()
                                .find(|e| {
                                    !e.legacy_surface_key.is_empty()
                                        && e.legacy_surface_key == sel.key
                                })
                                .map(|e| e.key.as_str())
                        }
                    })
                    .collect();
                if !selected_element_keys.is_empty() {
                    let elem_plan = resolve_element_hide_plan(
                        nodes,
                        &active_keys,
                        &pack.elements,
                        &selected_element_keys,
                    );
                    if surface_key.is_empty() && !elem_plan.hide_rects.is_empty() {
                        selected_element_keys[0].clone_into(&mut surface_key);
                    }
                    for rect in elem_plan.hide_rects {
                        if !rects.contains(&rect) {
                            rects.push(rect);
                        }
                    }
                    if elem_plan.nudge_scroll {
                        nudge_scroll = true;
                        if nudge_scroll_container.is_none() {
                            nudge_scroll_container = elem_plan.nudge_scroll_container;
                        }
                    }
                }
            }
            if pack.row_hide_rules.is_empty() {
                continue;
            }
            for rule in &pack.row_hide_rules {
                if !active_keys.contains(&rule.surface_key) {
                    continue;
                }
                let relevant = flow.selects.iter().any(|sel| {
                    sel.extension_id == *ext_id
                        && ((sel.kind == "surface" && sel.key == rule.surface_key)
                            || (!rule.entity_kind.is_empty() && sel.kind == rule.entity_kind))
                });
                if !relevant {
                    continue;
                }
                if surface_key.is_empty() {
                    surface_key.clone_from(&rule.surface_key);
                }
                for rect in matching_row_hide_rects(nodes, rule, flow, ext_id) {
                    if !rects.contains(&rect) {
                        rects.push(rect);
                    }
                }
            }
        }
    }
    SurfaceActionPlan {
        hide_rects: rects
            .into_iter()
            .map(|(left, top, right, bottom)| ScreenRect {
                left,
                top,
                right,
                bottom,
            })
            .collect(),
        surface_key,
        nudge_scroll,
        nudge_scroll_container: nudge_scroll_container.map(|(left, top, right, bottom)| {
            ScreenRect {
                left,
                top,
                right,
                bottom,
            }
        }),
        ..SurfaceActionPlan::default()
    }
}

fn resolve_in_app_redirect(
    bundle: &PolicyBundle,
    activity: &str,
    nodes: &[ScreenNode],
    verdict: &Verdict,
    target: Option<&SelectorRef>,
    packs: &[(String, ExtensionPack)],
) -> SurfaceActionPlan {
    let flow = bundle.flows.iter().find(|f| f.id == verdict.flow_id);
    let target_ext = target.map(|t| t.extension_id.as_str()).or_else(|| {
        flow.and_then(|f| {
            f.selects
                .iter()
                .find(|s| packs.iter().any(|(id, _)| id == &s.extension_id))
                .map(|s| s.extension_id.as_str())
        })
    });
    let Some(target_ext) = target_ext else {
        return SurfaceActionPlan::default();
    };
    let Some((_, pack)) = packs.iter().find(|(id, _)| id == target_ext) else {
        return SurfaceActionPlan::default();
    };

    let mut active_keys = matched_surfaces(nodes, activity, &pack.surfaces);
    if active_keys.is_empty() {
        active_keys.push(UNKNOWN_SURFACE.to_owned());
    }

    let mut target_surfaces = Vec::new();
    if let Some(t) = target
        && !t.key.is_empty()
    {
        target_surfaces.push(t.key.clone());
    }
    if let Some(flow) = flow
        && flow.select_mode() == SelectMode::AllExceptListed
    {
        for sel in &flow.selects {
            if sel.extension_id == target_ext
                && sel.kind == "surface"
                && !sel.key.is_empty()
                && !target_surfaces.contains(&sel.key)
            {
                target_surfaces.push(sel.key.clone());
            }
        }
    }

    let nav = plan_navigation(pack, &active_keys, &target_surfaces, nodes);
    let surface_key =
        if !nav.active_surface_key.is_empty() && nav.active_surface_key != UNKNOWN_SURFACE {
            nav.active_surface_key.clone()
        } else if !nav.target_surface_key.is_empty() {
            nav.target_surface_key.clone()
        } else {
            target.map_or_default(|t| t.key.clone())
        };

    SurfaceActionPlan {
        redirect_view_ids: nav.redirect_view_ids,
        redirect_back: nav.redirect_back,
        surface_key,
        nav_steps: nav.nav_steps,
        active_surface_key: nav.active_surface_key,
        ..SurfaceActionPlan::default()
    }
}

/// Evaluates all enabled `SocialApp` packs against a single browser URL, returning matched
/// `surface` selectors (with fail-closed `__unknown__` on owned hosts) and `WebEntityRule` hits.
#[must_use]
pub fn web_url_pack_selectors(bundle: &PolicyBundle, url: &str) -> Vec<SelectorRef> {
    let Some(parsed) = parse_url_host_and_path(url) else {
        return Vec::new();
    };
    let urls = vec![parsed];
    let mut selectors = Vec::new();
    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if manifest.extension_class() != ExtensionClass::SocialApp {
            continue;
        }
        let Ok(pack) = ExtensionPack::decode(installed.config.as_slice()) else {
            continue;
        };
        let in_web_host =
            !pack.web_hosts.is_empty() && host_matches_any(&urls[0].0, &pack.web_hosts);
        let mut keys = Vec::new();
        for surface in &pack.surfaces {
            if !surface.web_path_prefixes.is_empty()
                && web_prefix_matches(&urls, &surface.web_path_prefixes)
                && !keys.contains(&surface.key)
            {
                keys.push(surface.key.clone());
            }
        }
        if !in_web_host && keys.is_empty() {
            continue;
        }
        if keys.is_empty() {
            keys.push(UNKNOWN_SURFACE.to_owned());
        }
        for key in &keys {
            selectors.push(reference(&manifest.id, "surface", key));
        }
        if pack.web_entity_rules.is_empty() {
            selectors.extend(extract_web_entities(&urls, &manifest.id));
        } else {
            selectors.extend(extract_web_entities_from_rules(
                &urls,
                &keys,
                &pack.web_entity_rules,
                &manifest.id,
            ));
        }
    }
    selectors
}

/// Collects view-id hints from all enabled packs so Android's bounded `WindowNodes` snapshotter
/// prioritizes structural nodes for every installed app integration without app hardcoding.
#[must_use]
pub fn pack_view_id_hints(bundle: &PolicyBundle) -> Vec<String> {
    let mut hints = Vec::new();
    let mut push_hint = |raw: &str| {
        let token = raw
            .rsplit_once(":id/")
            .map_or(raw, |(_, suffix)| suffix)
            .trim();
        if !token.is_empty() && !hints.iter().any(|h: &String| h == token) {
            hints.push(token.to_owned());
        }
    };
    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if !matches!(
            manifest.extension_class(),
            ExtensionClass::SocialApp | ExtensionClass::Browser
        ) {
            continue;
        }
        let Ok(pack) = ExtensionPack::decode(installed.config.as_slice()) else {
            continue;
        };
        for hint in &pack.priority_view_id_hints {
            push_hint(hint);
        }
        for surface in &pack.surfaces {
            for id in surface
                .match_view_ids
                .iter()
                .chain(&surface.selected_view_ids)
                .chain(&surface.hide_view_ids)
                .chain(&surface.redirect_view_ids)
            {
                push_hint(id);
            }
        }
        for element in &pack.elements {
            for id in element
                .match_view_ids
                .iter()
                .chain(&element.ancestor_view_ids)
            {
                push_hint(id);
            }
        }
        for extractor in &pack.entity_extractors {
            for id in &extractor.view_ids {
                push_hint(id);
            }
        }
        for call in &pack.call_signals {
            for id in call.foreground_view_ids.iter().chain(&call.target_view_ids) {
                push_hint(id);
            }
        }
    }
    hints
}

fn reference(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::GuardedSurfacePattern;
    use lockin_proto::extension::v1::{
        ExtensionChoice, ExtensionManifest, ExtensionOrigin, InstalledExtension, SelectorMatch,
        SelectorSpec,
    };

    fn node(view_id: &str) -> ScreenNode {
        ScreenNode {
            text: String::new(),
            content_desc: String::new(),
            view_id: view_id.to_owned(),
            class_name: "android.widget.TextView".to_owned(),
            package_name: "org.mozilla.firefox".to_owned(),
            focused: false,
            ..ScreenNode::default()
        }
    }

    fn installed(
        id: &str,
        class: ExtensionClass,
        kind: &str,
        pack: &ExtensionPack,
        enabled: bool,
    ) -> InstalledExtension {
        InstalledExtension {
            enabled,
            manifest: Some(ExtensionManifest {
                id: id.to_owned(),
                version: "1".to_owned(),
                origin: i32::from(ExtensionOrigin::User),
                extension_class: i32::from(class),
                selectors: vec![SelectorSpec {
                    kind: kind.to_owned(),
                    r#match: i32::from(SelectorMatch::Exact),
                    key_example: "games".to_owned(),
                    ..SelectorSpec::default()
                }],
                config_type: PACK_CONFIG.to_owned(),
                ..ExtensionManifest::default()
            }),
            config: pack.encode_to_vec(),
            ..InstalledExtension::default()
        }
    }

    fn surface_pack(package_ids: &[&str], key: &str) -> ExtensionPack {
        ExtensionPack {
            package_ids: package_ids.iter().map(|id| (*id).to_owned()).collect(),
            surfaces: vec![GuardedSurfacePattern {
                key: key.to_owned(),
                match_view_ids: vec!["org.mozilla.firefox:id/url_bar".to_owned()],
                ..GuardedSurfacePattern::default()
            }],
            ..ExtensionPack::default()
        }
    }

    fn selectors(
        bundle: &PolicyBundle,
        package: &str,
        membership: impl Fn(&str, &str) -> bool,
        media: &[String],
    ) -> Vec<SelectorRef> {
        pack_selectors(
            bundle,
            package,
            "org.mozilla.firefox.Browser",
            &[node("org.mozilla.firefox:id/url_bar")],
            "news.example",
            membership,
            media,
        )
    }

    #[test]
    fn a_browser_pack_hits_only_when_the_package_and_a_surface_match() {
        let browser = surface_pack(&["org.mozilla.firefox"], "omnibar");
        let bundle = PolicyBundle {
            extensions: vec![installed(
                "lockin.user.browser.firefox",
                ExtensionClass::Browser,
                "page",
                &browser,
                true,
            )],
            ..PolicyBundle::default()
        };
        let firefox = selectors(&bundle, "org.mozilla.firefox", |_, _| false, &[]);
        assert_eq!(firefox.len(), 1);
        assert_eq!(firefox[0].extension_id, "lockin.user.browser.firefox");
        assert_eq!(firefox[0].kind, "page");
        assert_eq!(firefox[0].key, "omnibar");
        assert_eq!(selectors(&bundle, "com.other.app", |_, _| false, &[]), []);
        let empty = installed(
            "lockin.user.browser.firefox",
            ExtensionClass::Browser,
            "page",
            &ExtensionPack {
                package_ids: vec!["org.mozilla.firefox".to_owned()],
                ..ExtensionPack::default()
            },
            true,
        );
        let bare = PolicyBundle {
            extensions: vec![empty],
            ..PolicyBundle::default()
        };
        assert_eq!(
            selectors(&bare, "org.mozilla.firefox", |_, _| false, &[]),
            []
        );
    }

    #[test]
    fn a_pack_listing_firefox_and_fenix_matches_either_package() {
        let both = surface_pack(&["org.mozilla.firefox", "org.mozilla.fenix"], "omnibar");
        let bundle = PolicyBundle {
            extensions: vec![installed(
                "lockin.user.browser.firefox",
                ExtensionClass::Browser,
                "page",
                &both,
                true,
            )],
            ..PolicyBundle::default()
        };
        for package in ["org.mozilla.firefox", "org.mozilla.fenix"] {
            let hit = selectors(&bundle, package, |_, _| false, &[]);
            assert_eq!(hit.len(), 1, "{package}");
            assert_eq!(hit[0].extension_id, "lockin.user.browser.firefox");
            assert_eq!(hit[0].key, "omnibar");
        }
        assert_eq!(
            selectors(&bundle, "org.mozilla.firefox_beta", |_, _| false, &[]),
            []
        );
    }

    #[test]
    fn a_site_list_pack_does_not_emit_a_hit() {
        let pack = ExtensionPack {
            choices: vec![ExtensionChoice {
                key: "news".to_owned(),
                label: "News".to_owned(),
            }],
            ..ExtensionPack::default()
        };
        let bundle = PolicyBundle {
            extensions: vec![installed(
                "lockin.user.site-lists",
                ExtensionClass::SiteList,
                "list",
                &pack,
                true,
            )],
            ..PolicyBundle::default()
        };
        assert_eq!(
            selectors(&bundle, "org.mozilla.firefox", |_, _| false, &[]),
            []
        );
        assert_eq!(
            selectors(
                &bundle,
                "org.mozilla.firefox",
                |key, host| key == "news" && host == "news.example",
                &[],
            ),
            []
        );
    }

    #[test]
    fn free_media_follows_the_supplied_types_and_app_class_emits_nothing() {
        let media = ExtensionPack {
            choices: vec![ExtensionChoice {
                key: "video".to_owned(),
                label: "Video".to_owned(),
            }],
            ..ExtensionPack::default()
        };
        let detected = ExtensionPack {
            package_ids: vec!["org.mozilla.firefox".to_owned()],
            ..ExtensionPack::default()
        };
        let bundle = PolicyBundle {
            extensions: vec![
                installed(
                    "lockin.user.free-media",
                    ExtensionClass::FreeMedia,
                    "media_type",
                    &media,
                    true,
                ),
                installed(
                    "lockin.user.detected-class",
                    ExtensionClass::App,
                    "detected",
                    &detected,
                    true,
                ),
            ],
            ..PolicyBundle::default()
        };
        assert_eq!(
            selectors(&bundle, "org.mozilla.firefox", |_, _| true, &[]),
            []
        );
        assert_eq!(
            selectors(
                &bundle,
                "org.mozilla.firefox",
                |_, _| false,
                &["video".to_owned()],
            ),
            []
        );
        let mut disabled = bundle;
        disabled.extensions[0].enabled = false;
        assert_eq!(
            selectors(
                &disabled,
                "org.mozilla.firefox",
                |_, _| false,
                &["video".to_owned()]
            ),
            []
        );
    }

    fn instagram_bundle() -> PolicyBundle {
        use lockin_proto::policy::v1::{
            Flow, HideSurfaceAction, RedirectAction, ResponseLadder, ResponseStep,
        };
        let pack = ExtensionPack {
            package_ids: vec!["com.instagram.android".to_owned()],
            surfaces: vec![
                GuardedSurfacePattern {
                    key: "reels".to_owned(),
                    match_view_ids: vec!["com.instagram.android:id/root_clips_layout".to_owned()],
                    require_visible: true,
                    redirect_view_ids: vec!["com.instagram.android:id/direct_tab".to_owned()],
                    redirect_back: true,
                    web_path_prefixes: vec!["instagram.com/reels".to_owned()],
                    ..GuardedSurfacePattern::default()
                },
                GuardedSurfacePattern {
                    key: "reels_button".to_owned(),
                    match_view_ids: vec!["com.instagram.android:id/clips_tab".to_owned()],
                    hide_view_ids: vec!["com.instagram.android:id/clips_tab".to_owned()],
                    require_visible: true,
                    ..GuardedSurfacePattern::default()
                },
                GuardedSurfacePattern {
                    key: "direct".to_owned(),
                    selected_view_ids: vec!["com.instagram.android:id/direct_tab".to_owned()],
                    match_view_ids: vec![
                        "com.instagram.android:id/direct_inbox_action_bar".to_owned(),
                    ],
                    require_visible: true,
                    ..GuardedSurfacePattern::default()
                },
            ],
            ..ExtensionPack::default()
        };
        let hide_flow = Flow {
            id: "hide-reels-tab".to_owned(),
            enabled: true,
            selects: vec![reference(
                "lock-in.extension.social.instagram",
                "surface",
                "reels_button",
            )],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::HideSurface(
                        HideSurfaceAction::default(),
                    )),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        };
        let redirect_flow = Flow {
            id: "dm-only".to_owned(),
            enabled: true,
            selects: vec![reference(
                "lock-in.extension.social.instagram",
                "surface",
                "reels",
            )],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Redirect(RedirectAction {
                        target: Some(reference(
                            "lock-in.extension.social.instagram",
                            "surface",
                            "direct",
                        )),
                    })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        };
        PolicyBundle {
            extensions: vec![installed(
                "lock-in.extension.social.instagram",
                ExtensionClass::SocialApp,
                "surface",
                &pack,
                true,
            )],
            flows: vec![hide_flow, redirect_flow],
            ..PolicyBundle::default()
        }
    }

    #[test]
    fn social_app_pack_matches_web_urls_and_resolves_hide_and_redirect() {
        use lockin_proto::policy::v1::{HideSurfaceAction, RedirectAction, ResponseStep};

        let bundle = instagram_bundle();
        let browser_node = ScreenNode {
            text: "https://www.instagram.com/reels/abc/".to_owned(),
            view_id: "com.android.chrome:id/url_bar".to_owned(),
            class_name: "android.widget.EditText".to_owned(),
            package_name: "com.android.chrome".to_owned(),
            ..ScreenNode::default()
        };
        let web_hits = pack_selectors(
            &bundle,
            "com.android.chrome",
            "",
            &[browser_node],
            "",
            |_, _| false,
            &[],
        );
        assert_eq!(web_hits.len(), 1);
        assert_eq!(web_hits[0].key, "reels");

        let clips_tab = ScreenNode {
            view_id: "com.instagram.android:id/clips_tab".to_owned(),
            visible_to_user: true,
            bounds: Some((216, 2251, 432, 2357)),
            ..ScreenNode::default()
        };
        let hide_verdict = Verdict {
            flow_id: "hide-reels-tab".to_owned(),
            step: Some(ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::HideSurface(
                    HideSurfaceAction::default(),
                )),
                ..ResponseStep::default()
            }),
            ..Verdict::default()
        };
        let hide_plan = resolve_surface_action(
            &bundle,
            "com.instagram.android",
            "",
            std::slice::from_ref(&clips_tab),
            &hide_verdict,
        );
        assert_eq!(hide_plan.hide_rects.len(), 1);
        assert_eq!(hide_plan.hide_rects[0].left, 216);
        assert_eq!(hide_plan.hide_rects[0].right, 432);

        let reels_node = ScreenNode {
            view_id: "com.instagram.android:id/root_clips_layout".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 0, 1080, 2251)),
            ..ScreenNode::default()
        };
        let redirect_verdict = Verdict {
            flow_id: "dm-only".to_owned(),
            step: Some(ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Redirect(RedirectAction {
                    target: Some(reference(
                        "lock-in.extension.social.instagram",
                        "surface",
                        "direct",
                    )),
                })),
                ..ResponseStep::default()
            }),
            ..Verdict::default()
        };
        let redirect_plan = resolve_surface_action(
            &bundle,
            "com.instagram.android",
            "",
            &[reels_node],
            &redirect_verdict,
        );
        assert_eq!(
            redirect_plan.redirect_view_ids,
            vec!["com.instagram.android:id/direct_tab".to_owned()]
        );
        assert!(redirect_plan.redirect_back);
    }
}
