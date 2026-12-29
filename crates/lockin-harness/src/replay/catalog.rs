use std::fs;
use std::path::Path;

use lockin_proto::builtin::v1::{
    CallSignalPattern, EntityExtractor, GuardedSurfacePattern, InlineElementPattern, NavActionKind,
    NavEdge, NotificationRulePattern, RowHideRule, WebControlKind, WebControlPattern,
    WebEntityRule,
};
use lockin_proto::extension::v1::{
    ExtensionClass, ExtensionManifest, ExtensionOrigin, ExtensionPack, InstalledExtension,
    SelectorMatch, SelectorSpec,
};
use prost::Message;
use serde::Deserialize;

use crate::error::HarnessError;

#[derive(Debug, Deserialize)]
struct ExtensionsCatalogFile {
    extensions: Vec<CatalogExtensionEntry>,
}

#[derive(Debug, Deserialize)]
struct CatalogExtensionEntry {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    selectors: Vec<CatalogSelectorEntry>,
    #[serde(default)]
    package_ids: Vec<String>,
    #[serde(default)]
    surfaces: Vec<CatalogSurfaceEntry>,
    #[serde(default)]
    entity_extractors: Vec<CatalogEntityExtractorEntry>,
    #[serde(default)]
    row_hide_rules: Vec<CatalogRowHideRuleEntry>,
    #[serde(default)]
    notification_patterns: Vec<CatalogNotificationPatternEntry>,
    #[serde(default)]
    web_hosts: Vec<String>,
    #[serde(default)]
    elements: Vec<CatalogElementEntry>,
    #[serde(default)]
    web_entity_rules: Vec<CatalogWebEntityRuleEntry>,
    #[serde(default)]
    web_controls: Vec<CatalogWebControlEntry>,
    #[serde(default)]
    call_signals: Vec<CatalogCallSignalEntry>,
    #[serde(default)]
    default_redirect_surface: String,
    #[serde(default)]
    priority_view_id_hints: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CatalogNavEdgeEntry {
    to_surface: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    cost: i32,
}

#[derive(Debug, Deserialize)]
struct CatalogElementEntry {
    key: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    required_surface_keys: Vec<String>,
    #[serde(default)]
    match_view_ids: Vec<String>,
    #[serde(default)]
    match_text: Vec<String>,
    #[serde(default)]
    ancestor_view_ids: Vec<String>,
    #[serde(default)]
    ancestor_class_names: Vec<String>,
    #[serde(default)]
    min_height: i32,
    #[serde(default)]
    max_height: i32,
    #[serde(default)]
    nudge_scroll: bool,
    #[serde(default)]
    web_hide_selectors: Vec<String>,
    #[serde(default)]
    web_ancestor_selector: String,
    #[serde(default)]
    web_match_text: Vec<String>,
    #[serde(default)]
    legacy_surface_key: String,
}

#[derive(Debug, Deserialize)]
struct CatalogWebEntityRuleEntry {
    selector_kind: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    required_surface_keys: Vec<String>,
    #[serde(default)]
    url_path_regex: String,
    #[serde(default)]
    capture_group: i32,
    #[serde(default)]
    dom_selectors: Vec<String>,
    #[serde(default)]
    dom_attr: String,
    #[serde(default)]
    dom_value_regex: String,
    #[serde(default)]
    strip_prefix: String,
    #[serde(default)]
    ignore_values: Vec<String>,
    #[serde(default)]
    emit_unknown_on_surface: bool,
}

#[derive(Debug, Deserialize)]
struct CatalogWebControlEntry {
    key: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    control_kind: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    surface_keys: Vec<String>,
    #[serde(default)]
    params: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct CatalogCallSignalEntry {
    #[serde(default)]
    signal_prefix: String,
    #[serde(default)]
    notification_channel_ids: Vec<String>,
    #[serde(default)]
    notification_text_contains: Vec<String>,
    #[serde(default)]
    ongoing_only: bool,
    #[serde(default)]
    foreground_view_ids: Vec<String>,
    #[serde(default)]
    foreground_text_contains: Vec<String>,
    #[serde(default)]
    target_view_ids: Vec<String>,
    #[serde(default)]
    web_hosts: Vec<String>,
    #[serde(default)]
    web_active_selectors: Vec<String>,
    #[serde(default)]
    web_target_selectors: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CatalogSelectorEntry {
    kind: String,
    #[serde(default)]
    r#match: String,
}

#[derive(Debug, Deserialize)]
struct CatalogEntityExtractorEntry {
    selector_kind: String,
    #[serde(default)]
    required_surface_keys: Vec<String>,
    #[serde(default)]
    view_ids: Vec<String>,
    #[serde(default)]
    read_content_desc: bool,
    #[serde(default)]
    strip_prefix: String,
    #[serde(default)]
    ignore_values: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CatalogRowHideRuleEntry {
    surface_key: String,
    #[serde(default)]
    entity_kind: String,
    #[serde(default)]
    row_view_ids: Vec<String>,
    #[serde(default)]
    after_anchor_text: String,
    #[serde(default)]
    min_height: i32,
    #[serde(default)]
    max_height: i32,
    #[serde(default)]
    keep_text_contains: Vec<String>,
    #[serde(default)]
    keep_when_surface_excepted: String,
}

#[derive(Debug, Deserialize)]
struct CatalogNotificationPatternEntry {
    category_key: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    channel_ids: Vec<String>,
    #[serde(default)]
    text_contains: Vec<String>,
    #[serde(default)]
    extract_sender: bool,
}

#[derive(Debug, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
struct CatalogSurfaceEntry {
    key: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    match_text: Vec<String>,
    #[serde(default)]
    match_view_ids: Vec<String>,
    #[serde(default)]
    activity_classes: Vec<String>,
    #[serde(default)]
    selected_view_ids: Vec<String>,
    #[serde(default)]
    exclude_view_ids: Vec<String>,
    #[serde(default)]
    exclude_text: Vec<String>,
    #[serde(default)]
    require_visible: bool,
    #[serde(default)]
    hide_view_ids: Vec<String>,
    #[serde(default)]
    redirect_view_ids: Vec<String>,
    #[serde(default)]
    redirect_back: bool,
    #[serde(default)]
    web_path_prefixes: Vec<String>,
    #[serde(default)]
    web_hide_selectors: Vec<String>,
    #[serde(default)]
    group: String,
    #[serde(default)]
    is_modal: bool,
    #[serde(default)]
    web_canonical_url: String,
    #[serde(default)]
    nav_edges: Vec<CatalogNavEdgeEntry>,
    #[serde(default)]
    deep_link_uris: Vec<String>,
    #[serde(default)]
    allow_as_redirect_target: bool,
}

#[allow(clippy::too_many_lines)]
fn build_social_pack(entry: CatalogExtensionEntry) -> (ExtensionPack, Vec<SelectorSpec>) {
    let pack = ExtensionPack {
        package_ids: entry.package_ids,
        surfaces: entry
            .surfaces
            .into_iter()
            .map(|surface| GuardedSurfacePattern {
                key: surface.key,
                display_name: surface.display_name,
                match_text: surface.match_text,
                match_view_ids: surface.match_view_ids,
                activity_classes: surface.activity_classes,
                selected_view_ids: surface.selected_view_ids,
                exclude_view_ids: surface.exclude_view_ids,
                exclude_text: surface.exclude_text,
                require_visible: surface.require_visible,
                hide_view_ids: surface.hide_view_ids,
                redirect_view_ids: surface.redirect_view_ids,
                redirect_back: surface.redirect_back,
                web_path_prefixes: surface.web_path_prefixes,
                web_hide_selectors: surface.web_hide_selectors,
                group: surface.group,
                is_modal: surface.is_modal,
                web_canonical_url: surface.web_canonical_url,
                nav_edges: surface
                    .nav_edges
                    .into_iter()
                    .map(|edge| NavEdge {
                        to_surface: edge.to_surface,
                        action: i32::from(parse_nav_action(&edge.action)),
                        target: edge.target,
                        cost: edge.cost,
                    })
                    .collect(),
                deep_link_uris: surface.deep_link_uris,
                allow_as_redirect_target: surface.allow_as_redirect_target,
                ..GuardedSurfacePattern::default()
            })
            .collect(),
        entity_extractors: entry
            .entity_extractors
            .into_iter()
            .map(|item| EntityExtractor {
                selector_kind: item.selector_kind,
                required_surface_keys: item.required_surface_keys,
                view_ids: item.view_ids,
                read_content_desc: item.read_content_desc,
                strip_prefix: item.strip_prefix,
                ignore_values: item.ignore_values,
            })
            .collect(),
        row_hide_rules: entry
            .row_hide_rules
            .into_iter()
            .map(|item| RowHideRule {
                surface_key: item.surface_key,
                entity_kind: item.entity_kind,
                row_view_ids: item.row_view_ids,
                after_anchor_text: item.after_anchor_text,
                min_height: item.min_height,
                max_height: item.max_height,
                keep_text_contains: item.keep_text_contains,
                keep_when_surface_excepted: item.keep_when_surface_excepted,
            })
            .collect(),
        notification_patterns: entry
            .notification_patterns
            .into_iter()
            .map(|item| NotificationRulePattern {
                category_key: item.category_key,
                display_name: item.display_name,
                channel_ids: item.channel_ids,
                text_contains: item.text_contains,
                extract_sender: item.extract_sender,
            })
            .collect(),
        web_hosts: entry.web_hosts,
        elements: entry
            .elements
            .into_iter()
            .map(|e| InlineElementPattern {
                key: e.key,
                display_name: e.display_name,
                group: e.group,
                required_surface_keys: e.required_surface_keys,
                match_view_ids: e.match_view_ids,
                match_text: e.match_text,
                ancestor_view_ids: e.ancestor_view_ids,
                ancestor_class_names: e.ancestor_class_names,
                min_height: e.min_height,
                max_height: e.max_height,
                nudge_scroll: e.nudge_scroll,
                web_hide_selectors: e.web_hide_selectors,
                web_ancestor_selector: e.web_ancestor_selector,
                web_match_text: e.web_match_text,
                legacy_surface_key: e.legacy_surface_key,
            })
            .collect(),
        web_entity_rules: entry
            .web_entity_rules
            .into_iter()
            .map(|r| WebEntityRule {
                selector_kind: r.selector_kind,
                hosts: r.hosts,
                required_surface_keys: r.required_surface_keys,
                url_path_regex: r.url_path_regex,
                capture_group: r.capture_group,
                dom_selectors: r.dom_selectors,
                dom_attr: r.dom_attr,
                dom_value_regex: r.dom_value_regex,
                strip_prefix: r.strip_prefix,
                ignore_values: r.ignore_values,
                emit_unknown_on_surface: r.emit_unknown_on_surface,
            })
            .collect(),
        web_controls: entry
            .web_controls
            .into_iter()
            .map(|c| WebControlPattern {
                key: c.key,
                display_name: c.display_name,
                description: c.description,
                control_kind: i32::from(parse_web_control_kind(&c.control_kind)),
                hosts: c.hosts,
                surface_keys: c.surface_keys,
                params: c.params,
            })
            .collect(),
        call_signals: entry
            .call_signals
            .into_iter()
            .map(|cs| CallSignalPattern {
                signal_prefix: cs.signal_prefix,
                notification_channel_ids: cs.notification_channel_ids,
                notification_text_contains: cs.notification_text_contains,
                ongoing_only: cs.ongoing_only,
                foreground_view_ids: cs.foreground_view_ids,
                foreground_text_contains: cs.foreground_text_contains,
                target_view_ids: cs.target_view_ids,
                web_hosts: cs.web_hosts,
                web_active_selectors: cs.web_active_selectors,
                web_target_selectors: cs.web_target_selectors,
            })
            .collect(),
        default_redirect_surface: entry.default_redirect_surface,
        priority_view_id_hints: entry.priority_view_id_hints,
        ..ExtensionPack::default()
    };
    let selectors = if entry.selectors.is_empty() {
        vec![SelectorSpec {
            kind: "surface".to_owned(),
            r#match: i32::from(SelectorMatch::Exact),
            ..SelectorSpec::default()
        }]
    } else {
        entry
            .selectors
            .into_iter()
            .map(|spec| {
                let m = match spec.r#match.as_str() {
                    "exact_ignore_case" => SelectorMatch::ExactIgnoreCase,
                    "prefix" => SelectorMatch::Prefix,
                    _ => SelectorMatch::Exact,
                };
                SelectorSpec {
                    kind: spec.kind,
                    r#match: i32::from(m),
                    ..SelectorSpec::default()
                }
            })
            .collect()
    };
    (pack, selectors)
}

fn parse_nav_action(raw: &str) -> NavActionKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "click_view_id" => NavActionKind::ClickViewId,
        "click_content_desc" => NavActionKind::ClickContentDesc,
        "back" => NavActionKind::Back,
        "swipe_left" => NavActionKind::SwipeLeft,
        "swipe_right" => NavActionKind::SwipeRight,
        "deep_link" => NavActionKind::DeepLink,
        "web_url" => NavActionKind::WebUrl,
        _ => NavActionKind::Unspecified,
    }
}

fn parse_web_control_kind(raw: &str) -> WebControlKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "disable_autoplay" => WebControlKind::DisableAutoplay,
        "rewrite_url_prefix" => WebControlKind::RewriteUrlPrefix,
        "force_audio_only" => WebControlKind::ForceAudioOnly,
        "pause_media" => WebControlKind::PauseMedia,
        "hide_thumbnails" => WebControlKind::HideThumbnails,
        "mute_previews" => WebControlKind::MutePreviews,
        "force_restricted_mode" => WebControlKind::ForceRestrictedMode,
        _ => WebControlKind::Unspecified,
    }
}

pub(crate) fn load_social_app_extension(
    root: &Path,
    extension_id: &str,
) -> Result<InstalledExtension, HarnessError> {
    let raw = fs::read_to_string(root.join("catalog/extensions.json"))
        .map_err(|err| HarnessError::Check(format!("catalog/extensions.json: {err}")))?;
    let catalog: ExtensionsCatalogFile = serde_json::from_str(&raw)
        .map_err(|err| HarnessError::Check(format!("catalog/extensions.json: {err}")))?;
    let entry = catalog
        .extensions
        .into_iter()
        .find(|item| item.id == extension_id)
        .ok_or_else(|| HarnessError::Check(format!("catalog missing extension {extension_id}")))?;
    let id = entry.id.clone();
    let version = entry.version.clone();
    let (pack, selectors) = build_social_pack(entry);
    Ok(InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id,
            version,
            origin: i32::from(ExtensionOrigin::User),
            extension_class: i32::from(ExtensionClass::SocialApp),
            config_type: "lockin.extension.v1.ExtensionPack".to_owned(),
            selectors,
            ..ExtensionManifest::default()
        }),
        config: pack.encode_to_vec(),
        ..InstalledExtension::default()
    })
}
