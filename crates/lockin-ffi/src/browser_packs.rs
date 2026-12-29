//! Projects enabled `SocialApp` [`ExtensionPack`]s and active flows into browser-extension
//! [`WebAppPack`]s and origin-scoped [`PageAction`]s (shared by Linux `lockind` and Android
//! `BrowserHost`).

use lockin_phone_ui::{ELEMENT_KIND, pack_view_id_hints as collect_hints};
pub use lockin_phone_ui::{UNKNOWN_SURFACE, web_url_pack_selectors};
use lockin_proto::browser::v1::{
    ApplyControl, FilterCards, HideElement, PageAction, PolicyPush, WebAppPack, WebSurfaceRule,
    page_action,
};
use lockin_proto::extension::v1::{ExtensionClass, ExtensionPack, SelectorRef};
use lockin_proto::policy::v1::{Flow, SelectMode, response_step};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::{CoreError, decode_error};

const ACTION_TTL_MS: i64 = 86_400_000;
const CONTROL_KIND: &str = "control";

/// Encoded [`PolicyPush`] containing `web_app_packs` and active `page_actions` derived from
/// `bundle`.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn browser_policy_projection(bundle: Vec<u8>, now_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    let parsed = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let push = PolicyPush {
        revision: parsed.revision,
        web_app_packs: project_web_app_packs(&parsed),
        page_actions: project_page_actions(&parsed, now_unix_ms),
        ..PolicyPush::default()
    };
    Ok(push.encode_to_vec())
}

/// View-id hints collected from all enabled extension packs so Android's `WindowNodes` prioritizes
/// structural nodes for every installed app integration without app hardcoding.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pack_view_id_hints(bundle: Vec<u8>) -> Result<Vec<String>, CoreError> {
    let parsed = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    Ok(collect_hints(&parsed))
}

/// Encoded [`SelectorRef`]s matched by enabled `SocialApp` packs for a single browser URL.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn browser_url_pack_selectors(bundle: Vec<u8>, url: String) -> Result<Vec<Vec<u8>>, CoreError> {
    let parsed = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    Ok(web_url_pack_selectors(&parsed, &url)
        .into_iter()
        .map(|sel| sel.encode_to_vec())
        .collect())
}

/// Builds [`WebAppPack`] entries for every enabled `SocialApp` extension in `bundle`.
#[must_use]
pub fn project_web_app_packs(bundle: &PolicyBundle) -> Vec<WebAppPack> {
    let mut out = Vec::new();
    for (ext_id, display_name, pack) in enabled_social_packs(bundle) {
        let hosts = pack_hosts(&pack);
        if hosts.is_empty() {
            continue;
        }
        let surfaces = pack
            .surfaces
            .iter()
            .filter(|s| {
                !s.key.is_empty()
                    && (!s.web_path_prefixes.is_empty() || !s.web_canonical_url.is_empty())
            })
            .map(|s| WebSurfaceRule {
                key: s.key.clone(),
                web_path_prefixes: s.web_path_prefixes.clone(),
                web_canonical_url: s.web_canonical_url.clone(),
                is_modal: s.is_modal,
            })
            .collect();
        out.push(WebAppPack {
            extension_id: ext_id,
            display_name,
            hosts,
            default_redirect_surface: pack.default_redirect_surface,
            surfaces,
            entity_rules: pack.web_entity_rules,
            controls: pack.web_controls,
            call_signals: pack.call_signals,
        });
    }
    out
}

/// Builds origin-scoped [`PageAction`]s (`HideElement`, `FilterCards`, `ApplyControl`) for all
/// active enabled flows targeting installed `SocialApp` packs.
#[must_use]
pub fn project_page_actions(bundle: &PolicyBundle, now_unix_ms: i64) -> Vec<PageAction> {
    let packs = enabled_social_packs(bundle);
    if packs.is_empty() {
        return Vec::new();
    }
    let expires_at = now_unix_ms.saturating_add(ACTION_TTL_MS);
    let mut actions = Vec::new();
    let mut seq = 0u32;

    for flow in &bundle.flows {
        if !flow.enabled {
            continue;
        }
        // Only emit unconditional/always-on or active-step web actions here; gated flows still
        // get evaluated live via PageCheck (or when their gate is not set).
        if flow_has_gate(flow) {
            continue;
        }
        let is_hide = flow_has_hide_step(flow);
        let is_block_or_redirect = flow_has_block_or_redirect_step(flow);

        for (ext_id, _, pack) in &packs {
            let origins = pack_origins(pack);
            if origins.is_empty() {
                continue;
            }

            // 1. Web auto-controls (`kind == "control"`).
            for sel in &flow.selects {
                if sel.extension_id != *ext_id || sel.kind != CONTROL_KIND {
                    continue;
                }
                let Some(ctrl) = pack.web_controls.iter().find(|c| c.key == sel.key) else {
                    continue;
                };
                let path_prefixes = surface_path_prefixes(pack, &ctrl.surface_keys);
                let ctrl_origins = if ctrl.hosts.is_empty() {
                    origins.clone()
                } else {
                    hosts_to_origins(&ctrl.hosts)
                };
                for origin in ctrl_origins {
                    seq = seq.saturating_add(1);
                    actions.push(PageAction {
                        id: format!("ctrl:{}:{}:{seq}", flow.id, ctrl.key),
                        origin,
                        revision: bundle.revision,
                        expires_at_unix_ms: expires_at,
                        action: Some(page_action::Action::Control(ApplyControl {
                            extension_id: ext_id.clone(),
                            control_key: ctrl.key.clone(),
                            control_kind: ctrl.control_kind,
                            path_prefixes: path_prefixes.clone(),
                            params: ctrl.params.clone(),
                        })),
                    });
                }
            }

            // 2. Inline element hiding (`kind == "element"` or legacy surface alias) &
            //    surface web_hide_selectors under HideSurface flows.
            if is_hide {
                for sel in &flow.selects {
                    if sel.extension_id != *ext_id {
                        continue;
                    }
                    if sel.kind == "surface"
                        && let Some(surface) = pack.surfaces.iter().find(|s| s.key == sel.key)
                    {
                        for css in &surface.web_hide_selectors {
                            if css.trim().is_empty() {
                                continue;
                            }
                            for origin in &origins {
                                seq = seq.saturating_add(1);
                                actions.push(PageAction {
                                    id: format!("hide:{}:{}:{seq}", flow.id, surface.key),
                                    origin: origin.clone(),
                                    revision: bundle.revision,
                                    expires_at_unix_ms: expires_at,
                                    action: Some(page_action::Action::Hide(HideElement {
                                        selector: css.clone(),
                                        ancestor_selector: String::new(),
                                        match_text: Vec::new(),
                                        path_prefixes: Vec::new(),
                                    })),
                                });
                            }
                        }
                    }
                    let matched_elem = if sel.kind == ELEMENT_KIND {
                        pack.elements.iter().find(|e| e.key == sel.key)
                    } else if sel.kind == "surface" {
                        pack.elements.iter().find(|e| {
                            !e.legacy_surface_key.is_empty() && e.legacy_surface_key == sel.key
                        })
                    } else {
                        None
                    };
                    if let Some(elem) = matched_elem {
                        let path_prefixes =
                            surface_path_prefixes(pack, &elem.required_surface_keys);
                        for css in &elem.web_hide_selectors {
                            if css.trim().is_empty() {
                                continue;
                            }
                            for origin in &origins {
                                seq = seq.saturating_add(1);
                                actions.push(PageAction {
                                    id: format!("elem:{}:{}:{seq}", flow.id, elem.key),
                                    origin: origin.clone(),
                                    revision: bundle.revision,
                                    expires_at_unix_ms: expires_at,
                                    action: Some(page_action::Action::Hide(HideElement {
                                        selector: css.clone(),
                                        ancestor_selector: String::new(),
                                        match_text: Vec::new(),
                                        path_prefixes: path_prefixes.clone(),
                                    })),
                                });
                            }
                        }
                        if !elem.web_ancestor_selector.trim().is_empty()
                            && !elem.web_match_text.is_empty()
                        {
                            for origin in &origins {
                                seq = seq.saturating_add(1);
                                actions.push(PageAction {
                                    id: format!("elem-text:{}:{}:{seq}", flow.id, elem.key),
                                    origin: origin.clone(),
                                    revision: bundle.revision,
                                    expires_at_unix_ms: expires_at,
                                    action: Some(page_action::Action::Hide(HideElement {
                                        selector: elem.web_ancestor_selector.clone(),
                                        ancestor_selector: elem.web_ancestor_selector.clone(),
                                        match_text: elem.web_match_text.clone(),
                                        path_prefixes: path_prefixes.clone(),
                                    })),
                                });
                            }
                        }
                    }
                }
            }

            // 3. Entity card filtering (e.g. hide disallowed YouTube channel cards on Home/Search
            //    or blocked Discord server/DM rows).
            if is_hide || is_block_or_redirect {
                push_entity_card_filters(
                    bundle.revision,
                    expires_at,
                    flow,
                    ext_id,
                    pack,
                    &origins,
                    &mut seq,
                    &mut actions,
                );
            }
        }
    }

    actions
}

#[allow(clippy::too_many_arguments)]
fn push_entity_card_filters(
    revision: i64,
    expires_at: i64,
    flow: &Flow,
    ext_id: &str,
    pack: &ExtensionPack,
    origins: &[String],
    seq: &mut u32,
    actions: &mut Vec<PageAction>,
) {
    // Collect distinct entity kinds referenced by this flow for this pack.
    let mut entity_kinds: Vec<String> = Vec::new();
    for sel in &flow.selects {
        if sel.extension_id == *ext_id
            && !matches!(
                sel.kind.as_str(),
                "surface" | ELEMENT_KIND | CONTROL_KIND | ""
            )
            && !entity_kinds.contains(&sel.kind)
        {
            entity_kinds.push(sel.kind.clone());
        }
    }
    if entity_kinds.is_empty() {
        return;
    }

    let allowlist_mode = flow.select_mode() == SelectMode::AllExceptListed;
    for kind in entity_kinds {
        let keys: Vec<String> = flow
            .selects
            .iter()
            .filter(|s| s.extension_id == *ext_id && s.kind == kind && !s.key.trim().is_empty())
            .map(|s| s.key.trim().trim_start_matches('@').to_ascii_lowercase())
            .collect();
        if keys.is_empty() {
            continue;
        }
        // Only emit FilterCards when the pack declares a card-scoping rule (row_hide_rule or
        // WebEntityRule carrying DOM selectors for feed/list items).
        for rule in &pack.web_entity_rules {
            if rule.selector_kind != kind || rule.dom_selectors.is_empty() {
                continue;
            }
            let Some(card_sel) = rule.dom_selectors.first().filter(|s| s.contains("||")) else {
                continue;
            };
            let Some((card_selector, entity_selector)) = card_sel.split_once("||") else {
                continue;
            };
            let path_prefixes = surface_path_prefixes(pack, &rule.required_surface_keys);
            for origin in origins {
                *seq = seq.saturating_add(1);
                actions.push(PageAction {
                    id: format!("cards:{}:{kind}:{}", flow.id, *seq),
                    origin: origin.clone(),
                    revision,
                    expires_at_unix_ms: expires_at,
                    action: Some(page_action::Action::FilterCards(FilterCards {
                        extension_id: ext_id.to_owned(),
                        entity_kind: kind.clone(),
                        card_selector: card_selector.trim().to_owned(),
                        entity_selectors: vec![entity_selector.trim().to_owned()],
                        entity_attr: rule.dom_attr.clone(),
                        entity_regex: rule.dom_value_regex.clone(),
                        strip_prefix: rule.strip_prefix.clone(),
                        allowlist_mode,
                        keys: keys.clone(),
                        required_path_prefixes: path_prefixes.clone(),
                    })),
                });
            }
        }
    }
}

fn enabled_social_packs(bundle: &PolicyBundle) -> Vec<(String, String, ExtensionPack)> {
    let mut out = Vec::new();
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
        out.push((manifest.id.clone(), manifest.display_name.clone(), pack));
    }
    out
}

fn pack_hosts(pack: &ExtensionPack) -> Vec<String> {
    let mut hosts = Vec::new();
    let mut push = |raw: &str| {
        let host = raw
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if !host.is_empty() && !hosts.contains(&host) {
            hosts.push(host);
        }
    };
    for h in &pack.web_hosts {
        push(h);
    }
    for s in &pack.surfaces {
        for prefix in &s.web_path_prefixes {
            push(prefix);
        }
        if !s.web_canonical_url.is_empty() {
            push(&s.web_canonical_url);
        }
    }
    hosts
}

fn pack_origins(pack: &ExtensionPack) -> Vec<String> {
    hosts_to_origins(&pack_hosts(pack))
}

fn hosts_to_origins(hosts: &[String]) -> Vec<String> {
    let mut origins = Vec::new();
    for raw in hosts {
        let host = raw
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if host.is_empty() {
            continue;
        }
        let base = format!("https://{host}");
        if !origins.contains(&base) {
            origins.push(base);
        }
        if !host.starts_with("www.")
            && !host.starts_with("m.")
            && !host.starts_with("canary.")
            && !host.starts_with("ptb.")
        {
            let www = format!("https://www.{host}");
            if !origins.contains(&www) {
                origins.push(www);
            }
        }
    }
    origins
}

fn surface_path_prefixes(pack: &ExtensionPack, surface_keys: &[String]) -> Vec<String> {
    let mut prefixes = Vec::new();
    for key in surface_keys {
        if let Some(surface) = pack.surfaces.iter().find(|s| &s.key == key) {
            for raw in &surface.web_path_prefixes {
                if let Some((_, path)) = lockin_phone_ui::parse_url_host_and_path(raw) {
                    let norm = if path.is_empty() {
                        "/".to_owned()
                    } else {
                        path
                    };
                    if !prefixes.contains(&norm) {
                        prefixes.push(norm);
                    }
                }
            }
        }
    }
    prefixes
}

fn flow_has_gate(flow: &Flow) -> bool {
    flow.gate.as_ref().is_some_and(|g| g.kind.is_some()) || !flow.profile_id.trim().is_empty()
}

fn flow_has_hide_step(flow: &Flow) -> bool {
    flow.respond.as_ref().is_some_and(|ladder| {
        ladder
            .steps
            .iter()
            .any(|step| matches!(step.action, Some(response_step::Action::HideSurface(_))))
    })
}

fn flow_has_block_or_redirect_step(flow: &Flow) -> bool {
    flow.respond.as_ref().is_none_or(|ladder| {
        ladder.steps.is_empty()
            || ladder.steps.iter().any(|step| {
                matches!(
                    step.action,
                    Some(response_step::Action::Block(_) | response_step::Action::Redirect(_))
                )
            })
    })
}

/// True when `flow` references any `SocialApp` pack extension or web selector so it should be
/// projected to browser extensions in `PolicyPush`.
#[must_use]
pub fn flow_is_browser_relevant(flow: &Flow, bundle: &PolicyBundle) -> bool {
    if flow.tags.iter().any(|tag| tag == "night-device-site") {
        return false;
    }
    let social_ids: Vec<&str> = bundle
        .extensions
        .iter()
        .filter(|e| e.enabled)
        .filter_map(|e| e.manifest.as_ref())
        .filter(|m| m.extension_class() == ExtensionClass::SocialApp)
        .map(|m| m.id.as_str())
        .collect();
    flow.selects.iter().any(|s: &SelectorRef| {
        s.extension_id == "lockin.builtin.web"
            || s.kind == "host"
            || s.kind == "url"
            || s.kind == "keyword"
            || s.kind == "app_list"
            || s.kind == "list"
            || social_ids.contains(&s.extension_id.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::{
        GuardedSurfacePattern, InlineElementPattern, WebControlKind, WebControlPattern,
    };
    use lockin_proto::extension::v1::{ExtensionManifest, ExtensionOrigin, InstalledExtension};
    use lockin_proto::policy::v1::{HideSurfaceAction, ResponseLadder, ResponseStep};

    #[test]
    fn projects_web_app_packs_hide_elements_and_controls() {
        let pack = ExtensionPack {
            web_hosts: vec!["youtube.com".to_owned()],
            default_redirect_surface: "subscriptions".to_owned(),
            surfaces: vec![GuardedSurfacePattern {
                key: "shorts".to_owned(),
                web_path_prefixes: vec!["youtube.com/shorts".to_owned()],
                web_canonical_url: "https://www.youtube.com/shorts".to_owned(),
                ..GuardedSurfacePattern::default()
            }],
            elements: vec![InlineElementPattern {
                key: "shorts_shelf".to_owned(),
                web_hide_selectors: vec!["ytd-reel-shelf-renderer".to_owned()],
                ..InlineElementPattern::default()
            }],
            web_controls: vec![WebControlPattern {
                key: "disable_autoplay".to_owned(),
                control_kind: i32::from(WebControlKind::DisableAutoplay),
                hosts: vec!["youtube.com".to_owned()],
                ..WebControlPattern::default()
            }],
            ..ExtensionPack::default()
        };
        let bundle = PolicyBundle {
            revision: 7,
            extensions: vec![InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: "lock-in.extension.social.youtube".to_owned(),
                    display_name: "YouTube".to_owned(),
                    origin: i32::from(ExtensionOrigin::User),
                    extension_class: i32::from(ExtensionClass::SocialApp),
                    config_type: "lockin.extension.v1.ExtensionPack".to_owned(),
                    ..ExtensionManifest::default()
                }),
                config: pack.encode_to_vec(),
                ..InstalledExtension::default()
            }],
            flows: vec![
                Flow {
                    id: "hide-shorts".to_owned(),
                    enabled: true,
                    selects: vec![SelectorRef {
                        extension_id: "lock-in.extension.social.youtube".to_owned(),
                        kind: ELEMENT_KIND.to_owned(),
                        key: "shorts_shelf".to_owned(),
                        ..SelectorRef::default()
                    }],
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
                },
                Flow {
                    id: "no-autoplay".to_owned(),
                    enabled: true,
                    selects: vec![SelectorRef {
                        extension_id: "lock-in.extension.social.youtube".to_owned(),
                        kind: CONTROL_KIND.to_owned(),
                        key: "disable_autoplay".to_owned(),
                        ..SelectorRef::default()
                    }],
                    ..Flow::default()
                },
            ],
            ..PolicyBundle::default()
        };

        let web_packs = project_web_app_packs(&bundle);
        assert_eq!(web_packs.len(), 1);
        assert_eq!(
            web_packs[0].extension_id,
            "lock-in.extension.social.youtube"
        );
        assert_eq!(web_packs[0].surfaces.len(), 1);
        assert_eq!(web_packs[0].controls.len(), 1);

        let actions = project_page_actions(&bundle, 1_000);
        assert!(actions.iter().any(|a| {
            a.origin == "https://www.youtube.com"
                && matches!(
                    &a.action,
                    Some(page_action::Action::Hide(h)) if h.selector == "ytd-reel-shelf-renderer"
                )
        }));
        assert!(actions.iter().any(|a| {
            a.origin == "https://www.youtube.com"
                && matches!(
                    &a.action,
                    Some(page_action::Action::Control(c)) if c.control_key == "disable_autoplay"
                )
        }));
    }
}
