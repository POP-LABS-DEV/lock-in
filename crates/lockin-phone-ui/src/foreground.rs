//! Selectors for one foreground window.
//!
//! The enforcer copies the accessibility tree and calls [`foreground_selectors`]. Matching stays
//! in `lockin-policy`, which only sees the selectors this function names.

use prost::Message;

use lockin_proto::builtin::v1::PhoneUiSkin;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::sync::v1::PolicyBundle;

use crate::quick_settings::{QUICK_SETTINGS_ID, TILE_KIND, quick_settings_relaxations};
use crate::screen::hosts_from_nodes;
use crate::{
    GUARDED_SURFACE, HOST_KIND, PHONE_UI_CONFIG_TYPE, SETTINGS_GUARD_ID, ScreenNode, WEB_EXTENSION,
    lockin_relaxation_visible, matched_surfaces,
};

const KEYWORD_EXTENSION: &str = "lockin.builtin.keyword";
const KEYWORD_KIND: &str = "keyword";

/// App selector extension. The activity kind lives on the same extension.
pub const APPS_EXTENSION: &str = "lockin.builtin.apps";

/// Selector kind whose key is the package id.
pub const APP_KIND: &str = "app";

/// Selector kind whose key is [`activity_key`].
pub const ACTIVITY_KIND: &str = "activity";

/// `package/class`. The package is the part before the first slash.
#[must_use]
pub fn activity_key(package_name: &str, activity_class: &str) -> String {
    format!("{package_name}/{activity_class}")
}

/// App, activity, guarded surfaces, the settings-guard label, quick-settings tiles, and hosts.
///
/// An empty `activity_class` omits the activity selector. A skin is read from an enabled
/// extension whose config type is [`PHONE_UI_CONFIG_TYPE`]. A skin that names a settings
/// package emits a surface only when `package_name` is that package. A fixture skin with an
/// empty package still matches the window it was written for. The resolved settings intents
/// can include the permission controller, so that set is not enough on its own. The
/// settings-guard label is emitted only when `package_name` is one of `settings_packages` and
/// the bundle's fallback config names a label that is on screen. `settings_packages` is the set
/// resolved from the platform settings intents. A launcher icon that happens to say "Lock-In"
/// is not one of those packages.
/// A quick-settings tile that would turn the VPN, Internet, Private DNS, or the
/// Lock-In service off is a `tile` selector. The same words on any other node are
/// left alone. A host is
/// the URL on a `WebView` or `GeckoView` node, or the text of an unfocused address bar. In-app
/// webview hosts are omitted when `read_webview_urls` on the bundle's web config is false.
#[must_use]
pub fn foreground_selectors(
    bundle: &PolicyBundle,
    package_name: &str,
    activity_class: &str,
    nodes: &[ScreenNode],
    settings_packages: &[String],
) -> Vec<SelectorRef> {
    let mut selectors = vec![selector(APPS_EXTENSION, APP_KIND, package_name)];
    if !activity_class.is_empty() {
        selectors.push(selector(
            APPS_EXTENSION,
            ACTIVITY_KIND,
            &activity_key(package_name, activity_class),
        ));
    }
    for installed in &bundle.extensions {
        if !installed.enabled {
            continue;
        }
        let Some(manifest) = installed.manifest.as_ref() else {
            continue;
        };
        if manifest.config_type == PHONE_UI_CONFIG_TYPE {
            let Ok(skin) = PhoneUiSkin::decode(installed.config.as_slice()) else {
                continue;
            };
            if skin_covers_package(&skin, package_name) {
                for key in matched_surfaces(nodes, activity_class, &skin.surfaces) {
                    selectors.push(selector(&manifest.id, GUARDED_SURFACE, &key));
                }
            }
        }
    }
    if let Some(config) = bundle.settings_guard.as_ref() {
        let in_settings = settings_packages.iter().any(|pkg| pkg == package_name);
        if in_settings
            && !config.screen_category_id.is_empty()
            && lockin_relaxation_visible(nodes, &config.protected_labels)
        {
            selectors.push(selector(
                SETTINGS_GUARD_ID,
                GUARDED_SURFACE,
                &config.screen_category_id,
            ));
        }
    }
    for key in quick_settings_relaxations(nodes) {
        selectors.push(selector(QUICK_SETTINGS_ID, TILE_KIND, &key));
    }
    for host in hosts_from_nodes(nodes, read_webview_urls(bundle)) {
        selectors.push(selector(WEB_EXTENSION, HOST_KIND, &host));
    }

    // Keyword blocking: check if any flow's keyword selectors match the visible text
    selectors.extend(keyword_hit_selectors(bundle, package_name, nodes));

    selectors
}

fn read_webview_urls(bundle: &PolicyBundle) -> bool {
    bundle
        .web
        .as_ref()
        .is_some_and(|config| config.read_webview_urls)
}

/// A named settings package matches only that package. An empty package is a fixture.
fn skin_covers_package(skin: &PhoneUiSkin, package_name: &str) -> bool {
    skin.settings_package.is_empty() || skin.settings_package == package_name
}

fn selector(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

/// Extract all visible text from nodes and check against keyword flow selectors.
/// Returns hit selectors for each matched keyword.
fn keyword_hit_selectors(
    bundle: &PolicyBundle,
    package_name: &str,
    nodes: &[ScreenNode],
) -> Vec<SelectorRef> {
    // Collect all visible text from the accessibility tree
    let mut all_text = String::new();
    for node in nodes {
        if !node.text.is_empty() {
            all_text.push_str(&node.text);
            all_text.push(' ');
        }
        if !node.content_desc.is_empty() {
            all_text.push_str(&node.content_desc);
            all_text.push(' ');
        }
    }
    let all_text_lower = all_text.to_ascii_lowercase();

    // Find all keyword flow selectors in the bundle
    let mut matched_keywords = Vec::new();
    for flow in &bundle.flows {
        if !flow.enabled {
            continue;
        }
        for select in &flow.selects {
            if select.extension_id == KEYWORD_EXTENSION && select.kind == KEYWORD_KIND {
                // Check if this flow applies to the current package (scan scope)
                if !keyword_flow_applies_to_package(select, package_name) {
                    continue;
                }
                // Check each keyword in the flow's params
                if let Some(keywords_param) = select.params.get("keywords") {
                    for keyword in keywords_param.split('|') {
                        let keyword_lower = keyword.to_ascii_lowercase();
                        if all_text_lower.contains(&keyword_lower) {
                            matched_keywords.push(keyword.to_owned());
                        }
                    }
                }
            }
        }
    }

    // Deduplicate and create hit selectors
    matched_keywords.sort();
    matched_keywords.dedup();
    matched_keywords
        .into_iter()
        .map(|kw| selector(KEYWORD_EXTENSION, KEYWORD_KIND, &kw))
        .collect()
}

/// Check if a keyword flow's scan scope includes the given package.
fn keyword_flow_applies_to_package(select: &SelectorRef, package_name: &str) -> bool {
    let scan_scope = select
        .params
        .get("scanScope")
        .map_or("all_except_exempt", String::as_str);
    match scan_scope {
        "all_except_exempt" => {
            // Check exempt packages
            if let Some(exempt_param) = select.params.get("exemptPackages") {
                for exempt in exempt_param.split(',') {
                    if exempt == package_name {
                        return false;
                    }
                }
            }
            // Global exempt apps would be checked at a higher level
            true
        }
        "browsers_only" => crate::is_catalog_browser(package_name),
        "selected_packages_only" => {
            if let Some(scan_param) = select.params.get("scanPackages") {
                for pkg in scan_param.split(',') {
                    if pkg == package_name {
                        return true;
                    }
                }
            }
            false
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::{GuardedSurfacePattern, WebConfig};
    use lockin_proto::extension::v1::SelectorRef;

    use crate::installed_extension;
    use crate::quick_settings::QS_VPN;

    fn node(view_id: &str, text: &str) -> ScreenNode {
        ScreenNode {
            text: text.to_owned(),
            content_desc: String::new(),
            view_id: view_id.to_owned(),
            class_name: "android.widget.TextView".to_owned(),
            package_name: "dev.lockin.v2.harness".to_owned(),
            focused: false,
            ..ScreenNode::default()
        }
    }

    #[test]
    fn activity_key_keeps_the_package_and_the_class() {
        assert_eq!(
            activity_key("com.android.settings", "com.android.settings.Settings"),
            "com.android.settings/com.android.settings.Settings"
        );
    }

    #[test]
    fn a_view_id_names_the_surface_and_another_activity_does_not() {
        let skin = PhoneUiSkin {
            id: "harness".into(),
            surfaces: vec![GuardedSurfacePattern {
                key: "fixture".into(),
                match_view_ids: vec!["dev.lockin.v2.harness:id/guarded_toggle".into()],
                ..GuardedSurfacePattern::default()
            }],
            ..PhoneUiSkin::default()
        };
        let bundle = PolicyBundle {
            extensions: vec![installed_extension(&skin, 0)],
            ..PolicyBundle::default()
        };
        let package = "dev.lockin.v2.harness";
        let surface = foreground_selectors(
            &bundle,
            package,
            "dev.lockin.v2.harness.fixture.SurfaceActivity",
            &[node(
                "dev.lockin.v2.harness:id/guarded_toggle",
                "guarded toggle",
            )],
            &[],
        );
        assert!(
            surface
                .iter()
                .any(|selector| { selector.kind == APP_KIND && selector.key == package })
        );
        assert!(surface.iter().any(|selector| {
            selector.kind == ACTIVITY_KIND
                && selector.key
                    == "dev.lockin.v2.harness/dev.lockin.v2.harness.fixture.SurfaceActivity"
        }));
        assert!(surface.iter().any(|selector| {
            selector.extension_id == "lockin.phone.harness"
                && selector.kind == GUARDED_SURFACE
                && selector.key == "fixture"
        }));

        let allowed = foreground_selectors(
            &bundle,
            package,
            "dev.lockin.v2.harness.fixture.AllowedActivity",
            &[node("", "allowed activity")],
            &[],
        );
        assert!(
            allowed
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
        assert!(allowed.iter().any(|selector| {
            selector.kind == ACTIVITY_KIND && selector.key.ends_with("AllowedActivity")
        }));
    }

    #[test]
    fn a_named_settings_package_does_not_match_another_app() {
        let catalog = crate::bundled_catalog();
        let pixel = catalog
            .skins
            .iter()
            .find(|skin| skin.id == "pixel_9")
            .expect("pixel skin");
        let bundle = PolicyBundle {
            extensions: vec![installed_extension(pixel, 0)],
            ..PolicyBundle::default()
        };
        let nodes = [
            node("", "Lock-In"),
            node("", "Force stop"),
            node("", "Uninstall"),
        ];
        let resolved = [
            "com.android.settings".to_owned(),
            "com.google.android.permissioncontroller".to_owned(),
        ];
        let other_app = foreground_selectors(
            &bundle,
            "com.example.notes",
            "com.example.notes.Main",
            &nodes,
            &resolved,
        );
        assert!(
            other_app
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
        let controller = foreground_selectors(
            &bundle,
            "com.google.android.permissioncontroller",
            "com.android.permissioncontroller.permission.ui.ManagePermissionsActivity",
            &nodes,
            &resolved,
        );
        assert!(
            controller
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
        let settings = foreground_selectors(
            &bundle,
            "com.android.settings",
            "com.android.settings.spa.SpaActivity",
            &nodes,
            &[],
        );
        assert!(settings.iter().any(|selector| {
            selector.extension_id == "lockin.phone.pixel_9"
                && selector.kind == GUARDED_SURFACE
                && selector.key == "app_info"
        }));
    }

    #[test]
    fn the_settings_guard_label_is_a_surface_and_other_text_is_not() {
        let bundle = PolicyBundle {
            settings_guard: Some(crate::fallback_config()),
            ..PolicyBundle::default()
        };
        let settings = vec!["com.android.settings".to_owned()];
        let hit = foreground_selectors(
            &bundle,
            "com.android.settings",
            "com.android.settings.spa.SpaActivity",
            &[node("", "Lock-In v2"), node("", "Force stop")],
            &settings,
        );
        assert!(hit.iter().any(|selector| {
            selector.extension_id == SETTINGS_GUARD_ID
                && selector.kind == GUARDED_SURFACE
                && selector.key == "settings_disable"
        }));
        let name_only = foreground_selectors(
            &bundle,
            "com.android.settings",
            "com.android.settings.Settings",
            &[node("", "Lock-In v2"), node("", "TalkBack")],
            &settings,
        );
        assert!(
            name_only
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
        let other_app = foreground_selectors(
            &bundle,
            "com.android.settings",
            "com.android.settings.spa.SpaActivity",
            &[
                node("", "Chrome"),
                node("", "Force stop"),
                node("", "Permissions"),
            ],
            &settings,
        );
        assert!(
            other_app
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
        let launcher = foreground_selectors(
            &bundle,
            "com.google.android.apps.nexuslauncher",
            "com.google.android.apps.nexuslauncher.NexusLauncherActivity",
            &[node("", "Lock-In v2"), node("", "Force stop")],
            &settings,
        );
        assert!(
            launcher
                .iter()
                .all(|selector| selector.kind != GUARDED_SURFACE)
        );
    }

    fn web_bundle(read_webview_urls: bool) -> PolicyBundle {
        PolicyBundle {
            web: Some(WebConfig {
                read_webview_urls,
                ..WebConfig::default()
            }),
            ..PolicyBundle::default()
        }
    }

    fn host_keys(selectors: &[SelectorRef]) -> Vec<&str> {
        selectors
            .iter()
            .filter(|selector| selector.extension_id == WEB_EXTENSION && selector.kind == HOST_KIND)
            .map(|selector| selector.key.as_str())
            .collect()
    }

    #[test]
    fn the_package_stays_and_a_webview_host_is_added_only_when_reading_is_on() {
        let package = "com.example.chat";
        let nodes = [
            ScreenNode {
                text: "youtube.com".to_owned(),
                content_desc: "aaa.example".to_owned(),
                view_id: String::new(),
                class_name: "android.widget.TextView".to_owned(),
                package_name: package.to_owned(),
                focused: false,
                ..ScreenNode::default()
            },
            ScreenNode {
                text: "Home".to_owned(),
                content_desc: "https://blocked.example/watch".to_owned(),
                view_id: String::new(),
                class_name: "android.webkit.WebView".to_owned(),
                package_name: package.to_owned(),
                focused: false,
                ..ScreenNode::default()
            },
        ];
        let on = foreground_selectors(
            &web_bundle(true),
            package,
            "com.example.chat.Main",
            &nodes,
            &[],
        );
        assert!(
            on.iter()
                .any(|selector| selector.kind == APP_KIND && selector.key == package)
        );
        assert!(on.iter().any(|selector| {
            selector.kind == ACTIVITY_KIND
                && selector.key == "com.example.chat/com.example.chat.Main"
        }));
        assert_eq!(host_keys(&on), ["blocked.example"]);

        let off = foreground_selectors(&web_bundle(false), package, "", &nodes, &[]);
        assert!(
            off.iter()
                .any(|selector| selector.kind == APP_KIND && selector.key == package)
        );
        assert_eq!(host_keys(&off), Vec::<&str>::new());
        let missing = foreground_selectors(&PolicyBundle::default(), package, "", &nodes, &[]);
        assert_eq!(host_keys(&missing), Vec::<&str>::new());
    }

    #[test]
    fn an_unfocused_address_bar_still_counts_when_webview_reading_is_off() {
        let package = "com.android.chrome";
        let bar = ScreenNode {
            text: "blocked.example".to_owned(),
            content_desc: "youtube.com".to_owned(),
            view_id: "com.android.chrome:id/url_bar".to_owned(),
            class_name: "android.widget.EditText".to_owned(),
            package_name: package.to_owned(),
            focused: false,
            ..ScreenNode::default()
        };
        let open = foreground_selectors(
            &web_bundle(false),
            package,
            "",
            std::slice::from_ref(&bar),
            &[],
        );
        assert_eq!(host_keys(&open), ["blocked.example"]);
        let mut typing = bar;
        typing.focused = true;
        let focused = foreground_selectors(&web_bundle(true), package, "", &[typing], &[]);
        assert_eq!(host_keys(&focused), Vec::<&str>::new());
    }

    #[test]
    fn a_vpn_tile_is_a_tile_selector_and_not_a_host() {
        let shade = foreground_selectors(
            &PolicyBundle::default(),
            "com.android.systemui",
            "",
            &[
                ScreenNode {
                    text: String::new(),
                    content_desc: "VPN, On".to_owned(),
                    view_id: String::new(),
                    class_name: "com.android.systemui.qs.tileimpl.QSTileViewImpl".to_owned(),
                    package_name: "com.android.systemui".to_owned(),
                    focused: false,
                    ..ScreenNode::default()
                },
                ScreenNode {
                    text: "VPN".to_owned(),
                    content_desc: String::new(),
                    view_id: "com.android.systemui:id/notification_title".to_owned(),
                    class_name: "android.widget.TextView".to_owned(),
                    package_name: "com.android.systemui".to_owned(),
                    focused: false,
                    ..ScreenNode::default()
                },
            ],
            &[],
        );
        assert!(shade.iter().any(|selector| {
            selector.extension_id == QUICK_SETTINGS_ID
                && selector.kind == TILE_KIND
                && selector.key == QS_VPN
        }));
        assert!(shade.iter().all(|selector| selector.kind != HOST_KIND));
    }
}
