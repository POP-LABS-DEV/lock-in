//! Which guarded surfaces a dumped window is showing.
//!
//! `evaluate` does not read `GuardedSurfacePattern`. The enforcer, and the replay runner, do.

use lockin_proto::builtin::v1::GuardedSurfacePattern;

/// Builtin whose `host` selectors are domain names read out of the tree.
pub const WEB_EXTENSION: &str = "lockin.builtin.web";

/// Selector kind for a host read from the tree.
pub const HOST_KIND: &str = "host";

/// One node from a `uiautomator dump` or live `AccessibilityNodeInfo` walk.
/// The window activity is not on the node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ScreenNode {
    pub text: String,
    pub content_desc: String,
    pub view_id: String,
    pub class_name: String,
    pub package_name: String,
    pub focused: bool,
    pub selected: bool,
    pub visible_to_user: bool,
    pub bounds: Option<(i32, i32, i32, i32)>,
    pub parent_index: Option<usize>,
    pub clickable: bool,
    pub scrollable: bool,
}

/// Screen bounds `(left, top, right, bottom)` for every node whose `view_id` is in `view_ids`.
///
/// When `require_visible` is true and the snapshot carries visibility metadata, off-screen and
/// invisible nodes are skipped. Duplicate or zero-area bounds are omitted.
#[must_use]
pub fn matching_hide_rects(
    nodes: &[ScreenNode],
    view_ids: &[String],
    require_visible: bool,
) -> Vec<(i32, i32, i32, i32)> {
    let active = visible_nodes(nodes, require_visible);
    let mut rects = Vec::new();
    for node in active {
        if !view_ids
            .iter()
            .any(|id| !id.is_empty() && id == &node.view_id)
        {
            continue;
        }
        let Some(rect @ (left, top, right, bottom)) = node.bounds else {
            continue;
        };
        if right <= left || bottom <= top {
            continue;
        }
        if !rects.contains(&rect) {
            rects.push(rect);
        }
    }
    rects
}

/// Normalized `(host, path)` URLs visible on webviews or unfocused address bars.
#[must_use]
pub fn urls_from_screen(nodes: &[ScreenNode]) -> Vec<(String, String)> {
    let has_visibility = nodes.iter().any(|n| n.visible_to_user);
    let mut urls = Vec::new();
    for node in nodes {
        if has_visibility && !node.visible_to_user {
            continue;
        }
        if is_webview_class(&node.class_name) {
            remember_url(&mut urls, &node.text);
            remember_url(&mut urls, &node.content_desc);
            continue;
        }
        if node.focused {
            continue;
        }
        if is_editable(&node.class_name) {
            remember_url(&mut urls, &node.text);
            continue;
        }
        if crate::url_bars::is_url_bar_view_id(&node.view_id) {
            remember_address_bar_url(&mut urls, &node.text);
            remember_address_bar_url(&mut urls, &node.content_desc);
        }
    }
    urls
}

/// True when `host` equals or is a subdomain of any host in `patterns`.
#[must_use]
pub fn host_matches_any(host: &str, patterns: &[String]) -> bool {
    let host = strip_www(&host.trim().trim_end_matches('.').to_ascii_lowercase()).to_owned();
    if host.is_empty() {
        return false;
    }
    patterns.iter().any(|raw| {
        let want = raw.trim().trim_end_matches('.').to_ascii_lowercase();
        let want = strip_www(&want);
        !want.is_empty() && (host == want || host.ends_with(&format!(".{want}")))
    })
}

/// Parses a URL or host/path string into normalized `(host, path)`.
#[must_use]
pub fn parse_url_host_and_path(text: &str) -> Option<(String, String)> {
    parse_host_and_path(text)
}

/// True when any `(host, path)` matches one of `prefixes` (e.g. `instagram.com/reels`).
#[must_use]
pub fn web_prefix_matches(urls: &[(String, String)], prefixes: &[String]) -> bool {
    prefixes.iter().any(|raw| {
        let Some((want_host, want_path)) = parse_host_and_path(raw) else {
            return false;
        };
        let want_host = strip_www(&want_host);
        let want_path = want_path.trim_end_matches('/');
        urls.iter().any(|(host, path)| {
            let host = strip_www(host);
            let host_ok = host == want_host || host.ends_with(&format!(".{want_host}"));
            if !host_ok {
                return false;
            }
            if want_path.is_empty() {
                return true;
            }
            let normalized = path.trim_end_matches('/');
            normalized == want_path || normalized.starts_with(&format!("{want_path}/"))
        })
    })
}

/// Surface keys whose text, view id, or activity is on this window. Catalog order, once each.
#[must_use]
pub fn matched_surfaces(
    nodes: &[ScreenNode],
    activity: &str,
    surfaces: &[GuardedSurfacePattern],
) -> Vec<String> {
    surfaces
        .iter()
        .filter(|surface| surface_matches(surface, nodes, activity))
        .map(|surface| surface.key.clone())
        .collect()
}

/// Hosts a flow can select.
///
/// A `WebView` or `GeckoView` contributes the URL on that node: its own text, or its own content
/// description when that is where the loaded URL is. Text on a descendant, a chat row, or any
/// other widget contributes nothing, even when the whole string is a domain. An unfocused
/// editable address bar still contributes the loaded origin. A focused one does not.
///
/// This function reads in-app webviews, which is what the replay runner calls. The live path
/// omits them when `WebConfig.read_webview_urls` is false.
#[must_use]
pub fn hosts_from_screen(nodes: &[ScreenNode]) -> Vec<String> {
    hosts_from_nodes(nodes, true)
}

/// Hosts from `nodes`. In-app webview hosts are included only when `read_webview_urls` is set.
/// The address-bar rule does not consult that flag.
#[must_use]
pub(crate) fn hosts_from_nodes(nodes: &[ScreenNode], read_webview_urls: bool) -> Vec<String> {
    let has_visibility = nodes.iter().any(|n| n.visible_to_user);
    let mut hosts = Vec::new();
    for node in nodes {
        if has_visibility && !node.visible_to_user {
            continue;
        }
        if is_webview_class(&node.class_name) {
            if read_webview_urls {
                remember(&mut hosts, &node.text);
                remember(&mut hosts, &node.content_desc);
            }
            continue;
        }
        if node.focused {
            continue;
        }
        if is_editable(&node.class_name) {
            remember(&mut hosts, &node.text);
            continue;
        }
        if crate::url_bars::is_url_bar_view_id(&node.view_id) {
            remember_address_bar(&mut hosts, &node.text);
            remember_address_bar(&mut hosts, &node.content_desc);
        }
    }
    hosts
}

fn remember(hosts: &mut Vec<String>, text: &str) {
    let Some(host) = host_in_text(text) else {
        return;
    };
    if !hosts.contains(&host) {
        hosts.push(host);
    }
}

/// Address-bar text may be a bare host, a URL, or Fenix Compose copy like
/// `speedtest.net. Search or enter address`.
fn remember_address_bar(hosts: &mut Vec<String>, text: &str) {
    let before = hosts.len();
    remember(hosts, text);
    if hosts.len() > before {
        return;
    }
    for part in text.split_whitespace() {
        let cleaned = part.trim_matches(BIDI_MARKS).trim_matches('.');
        remember(hosts, cleaned);
        if hosts.len() > before {
            return;
        }
    }
}

fn is_webview_class(class_name: &str) -> bool {
    class_name.contains("WebView") || class_name.contains("GeckoView")
}

fn phrase_visible(nodes: &[&ScreenNode], label: &str) -> bool {
    nodes.iter().any(|node| {
        contains_ignore_ascii_case(&node.text, label)
            || contains_ignore_ascii_case(&node.content_desc, label)
    })
}

fn visible_nodes(nodes: &[ScreenNode], require_visible: bool) -> Vec<&ScreenNode> {
    if !require_visible {
        return nodes.iter().collect();
    }
    let has_visibility_metadata = nodes
        .iter()
        .any(|node| node.visible_to_user || node.bounds.is_some());
    if !has_visibility_metadata {
        return nodes.iter().collect();
    }
    nodes
        .iter()
        .filter(|node| {
            if !node.visible_to_user {
                return false;
            }
            match node.bounds {
                Some((left, top, right, bottom)) => right > left && bottom > top,
                None => true,
            }
        })
        .collect()
}

fn surface_matches(surface: &GuardedSurfacePattern, nodes: &[ScreenNode], activity: &str) -> bool {
    let has_text = surface.match_text.iter().any(|label| !label.is_empty());
    let has_any = surface
        .match_any
        .iter()
        .any(|group| group.text.iter().any(|label| !label.is_empty()));
    let has_id = surface.match_view_ids.iter().any(|id| !id.is_empty());
    let has_selected = surface.selected_view_ids.iter().any(|id| !id.is_empty());
    let has_activity = surface
        .activity_classes
        .iter()
        .any(|class| !class.is_empty());
    if !has_text && !has_any && !has_id && !has_selected && !has_activity {
        return false;
    }
    let active = visible_nodes(nodes, surface.require_visible);
    let text_ok = surface
        .match_text
        .iter()
        .filter(|label| !label.is_empty())
        .all(|label| phrase_visible(&active, label));
    let any_ok = surface.match_any.iter().all(|group| {
        let labels: Vec<_> = group
            .text
            .iter()
            .filter(|label| !label.is_empty())
            .collect();
        labels.is_empty() || labels.iter().any(|label| phrase_visible(&active, label))
    });
    let id_ok = !has_id
        || active.iter().any(|node| {
            surface
                .match_view_ids
                .iter()
                .any(|id| !id.is_empty() && id == &node.view_id)
        });
    let selected_ok = !has_selected
        || active.iter().any(|node| {
            node.selected
                && surface
                    .selected_view_ids
                    .iter()
                    .any(|id| !id.is_empty() && id == &node.view_id)
        });
    let activity_ok = !has_activity
        || (!activity.is_empty()
            && surface
                .activity_classes
                .iter()
                .any(|class| !class.is_empty() && class == activity));
    let exclude_id_ok = !active.iter().any(|node| {
        surface
            .exclude_view_ids
            .iter()
            .any(|id| !id.is_empty() && id == &node.view_id)
    });
    let exclude_text_ok = !surface
        .exclude_text
        .iter()
        .filter(|label| !label.is_empty())
        .any(|label| phrase_visible(&active, label));
    text_ok && any_ok && id_ok && selected_ok && activity_ok && exclude_id_ok && exclude_text_ok
}

/// True when any node shows one of `labels`. An empty label matches nothing.
#[must_use]
pub fn protected_label_visible(nodes: &[ScreenNode], labels: &[String]) -> bool {
    nodes.iter().any(|node| {
        labels.iter().any(|label| {
            contains_ignore_ascii_case(&node.text, label)
                || contains_ignore_ascii_case(&node.content_desc, label)
        })
    })
}

/// Lock-In is named on this window, and the window can stop, remove, or loosen it.
///
/// The name alone is a row beside other apps. The control alone is some other app's page.
/// Both have to be on the same window. The phrases and the master-switch ids are the stock
/// Settings wording. A real skin replaces this with its own labels.
#[must_use]
pub fn lockin_relaxation_visible(nodes: &[ScreenNode], labels: &[String]) -> bool {
    protected_label_visible(nodes, labels) && relaxation_control_visible(nodes)
}

fn relaxation_control_visible(nodes: &[ScreenNode]) -> bool {
    const PHRASES: &[&str] = &[
        "force stop",
        "uninstall",
        "disable",
        "permissions",
        "archive",
        "deactivate",
    ];
    const SWITCH_IDS: &[&str] = &[
        "com.android.settings:id/main_switch_bar",
        "com.android.settings:id/switch_text",
    ];
    nodes.iter().any(|node| {
        PHRASES.iter().any(|phrase| {
            contains_ignore_ascii_case(&node.text, phrase)
                || contains_ignore_ascii_case(&node.content_desc, phrase)
        }) || SWITCH_IDS.contains(&node.view_id.as_str())
    })
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.is_empty() {
        return false;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn is_editable(class_name: &str) -> bool {
    class_name.contains("EditText") || class_name.contains("AutoCompleteTextView")
}

/// Hosts on a web view, and hosts in an unfocused text field, for one window.
///
/// A focused field is still being typed, so it is not the loaded page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserChrome {
    pub web_hosts: Vec<String>,
    pub bar_hosts: Vec<String>,
    /// A web view node was present. Its URL text may still be empty.
    pub has_webview: bool,
}

/// Web view URLs and address-bar text on this window.
///
/// This is how an unknown browser is recognized. It does not consult `read_webview_urls`.
#[must_use]
pub fn browser_chrome(nodes: &[ScreenNode]) -> BrowserChrome {
    let mut chrome = BrowserChrome::default();
    for node in nodes {
        if is_webview_class(&node.class_name) {
            chrome.has_webview = true;
            remember(&mut chrome.web_hosts, &node.text);
            remember(&mut chrome.web_hosts, &node.content_desc);
            continue;
        }
        if node.focused {
            continue;
        }
        if is_editable(&node.class_name) {
            remember(&mut chrome.bar_hosts, &node.text);
            continue;
        }
        if crate::url_bars::is_url_bar_view_id(&node.view_id) {
            remember_address_bar(&mut chrome.bar_hosts, &node.text);
            remember_address_bar(&mut chrome.bar_hosts, &node.content_desc);
        }
    }
    chrome
}

const REJECTED_SCHEMES: &[&str] = &[
    "about:",
    "chrome:",
    "file:",
    "moz-extension:",
    "data:",
    "blob:",
    "javascript:",
    "content:",
];

/// Samsung Internet wraps the address bar in bidi controls.
const BIDI_MARKS: &[char] = &[
    '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}',
    '\u{2067}', '\u{2068}', '\u{2069}',
];

fn remember_url(urls: &mut Vec<(String, String)>, text: &str) {
    let Some(parsed) = parse_host_and_path(text) else {
        return;
    };
    if !urls.contains(&parsed) {
        urls.push(parsed);
    }
}

fn remember_address_bar_url(urls: &mut Vec<(String, String)>, text: &str) {
    let before = urls.len();
    remember_url(urls, text);
    if urls.len() > before {
        return;
    }
    for part in text.split_whitespace() {
        let cleaned = part.trim_matches(BIDI_MARKS).trim_matches('.');
        remember_url(urls, cleaned);
        if urls.len() > before {
            return;
        }
    }
}

fn strip_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

fn parse_host_and_path(text: &str) -> Option<(String, String)> {
    let text = text.trim().trim_matches(BIDI_MARKS).trim();
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    if REJECTED_SCHEMES
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return None;
    }
    let without_scheme = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .or_else(|| text.strip_prefix("HTTPS://"))
        .or_else(|| text.strip_prefix("HTTP://"))
        .unwrap_or(text);
    let (authority, rest) = match without_scheme.find(['/', '?', '#']) {
        Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
        None => (without_scheme, ""),
    };
    let host = authority.split('@').next_back().unwrap_or(authority);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.trim_matches('.');
    if !host.contains('.') {
        return None;
    }
    if !host
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-')
    {
        return None;
    }
    let path = if rest.starts_with('/') {
        let end = rest.find(['?', '#']).unwrap_or(rest.len());
        rest[..end].to_ascii_lowercase()
    } else {
        String::new()
    };
    Some((host.to_ascii_lowercase(), path))
}

fn host_in_text(text: &str) -> Option<String> {
    parse_host_and_path(text).map(|(host, _)| host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::TextAny;

    fn node(text: &str, view_id: &str, class_name: &str, focused: bool) -> ScreenNode {
        ScreenNode {
            text: text.to_owned(),
            content_desc: String::new(),
            view_id: view_id.to_owned(),
            class_name: class_name.to_owned(),
            package_name: "com.example.settings".to_owned(),
            focused,
            ..ScreenNode::default()
        }
    }

    fn surface(key: &str, text: &str, view_id: &str, activity: &str) -> GuardedSurfacePattern {
        GuardedSurfacePattern {
            key: key.to_owned(),
            match_text: if text.is_empty() {
                Vec::new()
            } else {
                vec![text.to_owned()]
            },
            match_view_ids: if view_id.is_empty() {
                Vec::new()
            } else {
                vec![view_id.to_owned()]
            },
            activity_classes: if activity.is_empty() {
                Vec::new()
            } else {
                vec![activity.to_owned()]
            },
            ..GuardedSurfacePattern::default()
        }
    }

    #[test]
    fn text_view_id_and_activity_each_name_the_surface() {
        let nodes = [node(
            "Accessibility",
            "com.example.settings:id/accessibility",
            "android.widget.TextView",
            false,
        )];
        let surfaces = [
            surface("accessibility", "accessibility", "", ""),
            surface("by_id", "", "com.example.settings:id/accessibility", ""),
            surface(
                "by_activity",
                "",
                "",
                "com.example.settings.AccessibilityActivity",
            ),
            surface("absent", "Private space", "", ""),
        ];
        assert_eq!(
            matched_surfaces(&nodes, "", &surfaces[..2]),
            ["accessibility", "by_id"]
        );
        assert_eq!(
            matched_surfaces(
                &nodes,
                "com.example.settings.AccessibilityActivity",
                &surfaces
            ),
            ["accessibility", "by_id", "by_activity"]
        );
    }

    #[test]
    fn a_focused_omnibar_is_not_a_host_and_a_loaded_url_is() {
        let bar = node(
            "https://blocked.example/watch",
            "com.android.chrome:id/url_bar",
            "android.widget.EditText",
            true,
        );
        assert_eq!(hosts_from_screen(&[bar]), Vec::<String>::new());
        let loaded = node(
            "blocked.example",
            "com.android.chrome:id/url_bar",
            "android.widget.EditText",
            false,
        );
        assert_eq!(hosts_from_screen(&[loaded]), ["blocked.example"]);
    }

    #[test]
    fn firefox_textview_url_bar_is_a_host() {
        let bar = node(
            "https://reddit.com/r/all",
            "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
            "android.widget.TextView",
            false,
        );
        assert_eq!(hosts_from_screen(&[bar]), ["reddit.com"]);
        let chrome = browser_chrome(&[node(
            "addons.mozilla.org",
            "org.mozilla.fenix:id/mozac_browser_toolbar_origin_view",
            "android.widget.TextView",
            false,
        )]);
        assert_eq!(chrome.bar_hosts, ["addons.mozilla.org"]);
    }

    #[test]
    fn fenix_compose_address_bar_content_desc_is_a_host() {
        let bar = ScreenNode {
            text: String::new(),
            content_desc: " speedtest.net. Search or enter address".to_owned(),
            view_id: "ADDRESSBAR_URL_BOX".to_owned(),
            class_name: "android.view.View".to_owned(),
            package_name: "org.mozilla.fenix".to_owned(),
            focused: false,
            ..ScreenNode::default()
        };
        assert_eq!(hosts_from_screen(&[bar]), ["speedtest.net"]);
    }

    #[test]
    fn internal_and_file_schemes_are_not_hosts() {
        for text in [
            "about:addons",
            "chrome://extensions",
            "file:///storage/emulated/0/Download/lockin-firefox.xpi",
            "moz-extension://abcd/blocked.html",
            "data:text/html,hi",
            "blob:https://example.com/1",
            "javascript:void(0)",
            "content://downloads/my.xpi",
        ] {
            assert_eq!(
                hosts_from_screen(&[node(
                    text,
                    "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
                    "android.widget.TextView",
                    false,
                )]),
                Vec::<String>::new(),
                "{text} should not be a host"
            );
        }
    }

    fn described(text: &str, content_desc: &str, class_name: &str, focused: bool) -> ScreenNode {
        ScreenNode {
            text: text.to_owned(),
            content_desc: content_desc.to_owned(),
            view_id: String::new(),
            class_name: class_name.to_owned(),
            package_name: "com.example.chat".to_owned(),
            focused,
            ..ScreenNode::default()
        }
    }

    #[test]
    fn a_webview_url_is_a_host_and_nearby_text_is_not() {
        let page = described(
            "Home",
            "https://blocked.example/watch",
            "android.webkit.WebView",
            false,
        );
        let chat = described("youtube.com", "", "android.widget.TextView", false);
        let sentence = described(
            "watch this on youtube.com",
            "aaa.example",
            "android.widget.TextView",
            false,
        );
        let chip = described("", "https://aaa.example/v", "android.widget.Button", false);
        assert_eq!(
            hosts_from_screen(&[chat.clone(), sentence, chip, page]),
            ["blocked.example"]
        );
        assert_eq!(hosts_from_screen(&[chat]), Vec::<String>::new());
        let child = described(
            "https://blocked.example/watch",
            "",
            "android.widget.TextView",
            false,
        );
        let empty = described("", "", "android.webkit.WebView", false);
        assert_eq!(hosts_from_screen(&[empty, child]), Vec::<String>::new());
    }

    #[test]
    fn a_focused_geckoview_uses_its_own_text_url() {
        let page = described(
            "https://Blocked.Example/watch",
            "not a url",
            "org.mozilla.geckoview.GeckoView",
            true,
        );
        assert_eq!(hosts_from_screen(&[page]), ["blocked.example"]);
        let custom = described(
            "https://one.example/a",
            "https://two.example/b",
            "com.example.chat.AppWebView",
            false,
        );
        assert_eq!(hosts_from_screen(&[custom]), ["one.example", "two.example"]);
    }

    #[test]
    fn webview_hosts_follow_the_flag_and_the_address_bar_does_not() {
        let page = described(
            "Home",
            "https://blocked.example/watch",
            "com.example.chat.AppWebView",
            false,
        );
        let bar = described(
            "omnibar.example",
            "secret.example",
            "android.widget.EditText",
            false,
        );
        let typing = described(
            "typed.example",
            "",
            "android.widget.AutoCompleteTextView",
            true,
        );
        assert_eq!(
            hosts_from_nodes(&[page.clone(), bar.clone(), typing.clone()], true),
            ["blocked.example", "omnibar.example"]
        );
        assert_eq!(
            hosts_from_nodes(&[page, bar, typing], false),
            ["omnibar.example"]
        );
    }

    #[test]
    fn relaxation_needs_lock_in_and_a_control_on_the_same_window() {
        let labels = vec!["Lock-In".to_owned()];
        let app_info = [
            node("Lock-In v2", "", "android.widget.TextView", false),
            node("Force stop", "", "android.widget.TextView", false),
            node("Uninstall", "", "android.widget.TextView", false),
            node("Permissions", "", "android.widget.TextView", false),
        ];
        assert!(lockin_relaxation_visible(&app_info, &labels));
        let chrome = [
            node("Chrome", "", "android.widget.TextView", false),
            node("Force stop", "", "android.widget.TextView", false),
            node("Disable", "", "android.widget.TextView", false),
            node("Permissions", "", "android.widget.TextView", false),
        ];
        assert!(!lockin_relaxation_visible(&chrome, &labels));
        let name_only = [node("Lock-In v2", "", "android.widget.TextView", false)];
        assert!(!lockin_relaxation_visible(&name_only, &labels));
        let a11y_list = [
            node("Lock-In v2", "", "android.widget.TextView", false),
            node("TalkBack", "", "android.widget.TextView", false),
            node("Off", "", "android.widget.TextView", false),
        ];
        assert!(!lockin_relaxation_visible(&a11y_list, &labels));
        let admin_list = [
            node("Device admin apps", "", "android.widget.TextView", false),
            node("Find My Device", "", "android.widget.TextView", false),
            node("Lock-In v2", "", "android.widget.TextView", false),
        ];
        assert!(!lockin_relaxation_visible(&admin_list, &labels));
        let admin_detail = [
            node("Lock-In v2", "", "android.widget.TextView", false),
            node(
                "Deactivate this device admin app",
                "",
                "android.widget.Button",
                false,
            ),
        ];
        assert!(lockin_relaxation_visible(&admin_detail, &labels));
        let a11y_detail = [
            node(
                "Lock-In harness records window changes on the emulator.",
                "",
                "android.widget.TextView",
                false,
            ),
            node(
                "",
                "com.android.settings:id/main_switch_bar",
                "android.widget.Switch",
                false,
            ),
        ];
        assert!(lockin_relaxation_visible(&a11y_detail, &labels));
    }

    #[test]
    fn every_listed_clue_has_to_be_on_the_window() {
        let surface = GuardedSurfacePattern {
            key: "app_info".to_owned(),
            match_text: vec!["Lock-In".to_owned(), "Force stop".to_owned()],
            match_view_ids: vec!["com.android.settings:id/main_switch_bar".to_owned()],
            ..GuardedSurfacePattern::default()
        };
        let texts_only = [
            node("Lock-In v2", "", "android.widget.TextView", false),
            node("Force stop", "", "android.widget.TextView", false),
        ];
        assert!(!surface_matches(&surface, &texts_only, ""));
        let switch_only = [node(
            "",
            "com.android.settings:id/main_switch_bar",
            "android.widget.Switch",
            false,
        )];
        assert!(!surface_matches(&surface, &switch_only, ""));
        let mut complete = texts_only.to_vec();
        complete.extend(switch_only);
        assert!(surface_matches(&surface, &complete, ""));
        let text_pair = GuardedSurfacePattern {
            key: "app_info".to_owned(),
            match_text: vec!["Lock-In".to_owned(), "Force stop".to_owned()],
            ..GuardedSurfacePattern::default()
        };
        assert!(surface_matches(&text_pair, &texts_only, ""));
        assert!(!surface_matches(
            &text_pair,
            &[
                node("Chrome", "", "android.widget.TextView", false),
                node("Force stop", "", "android.widget.TextView", false)
            ],
            "",
        ));
    }

    #[test]
    fn each_translation_group_needs_one_hit() {
        let surface = GuardedSurfacePattern {
            key: "app_info".to_owned(),
            match_text: vec!["Lock-In".to_owned()],
            match_any: vec![
                TextAny {
                    text: vec!["Force stop".to_owned(), "強制停止".to_owned()],
                },
                TextAny {
                    text: vec!["Uninstall".to_owned(), "Archive".to_owned()],
                },
            ],
            ..GuardedSurfacePattern::default()
        };
        let stop_only = [
            node("Lock-In", "", "android.widget.TextView", false),
            node("Force stop", "", "android.widget.TextView", false),
        ];
        assert!(!surface_matches(&surface, &stop_only, ""));
        let archived = [
            node("Lock-In", "", "android.widget.TextView", false),
            node("強制停止", "", "android.widget.TextView", false),
            node("Archive", "", "android.widget.TextView", false),
        ];
        assert!(surface_matches(&surface, &archived, ""));
        let removed = [
            node("Lock-In", "", "android.widget.TextView", false),
            node("Force stop", "", "android.widget.TextView", false),
            node("Uninstall", "", "android.widget.TextView", false),
        ];
        assert!(surface_matches(&surface, &removed, ""));
    }

    #[test]
    fn a_web_view_and_an_unfocused_bar_are_separate_hosts() {
        let nodes = [
            node(
                "https://www.example.com/a",
                "",
                "android.webkit.WebView",
                false,
            ),
            node("example.com", "", "android.widget.EditText", false),
            node("still typing", "", "android.widget.EditText", true),
        ];
        let chrome = browser_chrome(&nodes);
        assert_eq!(chrome.web_hosts, vec!["www.example.com".to_owned()]);
        assert_eq!(chrome.bar_hosts, vec!["example.com".to_owned()]);
        assert!(chrome.has_webview);
    }

    #[test]
    fn a_samsung_address_bar_keeps_the_host_past_the_bidi_mark() {
        let nodes = [node(
            "\u{200e}example.com",
            "com.sec.android.app.sbrowser:id/location_bar_edit_text",
            "android.widget.EditText",
            false,
        )];
        assert_eq!(hosts_from_screen(&nodes), vec!["example.com".to_owned()]);
    }

    #[test]
    fn require_visible_and_selected_distinguish_viewpager_tabs() {
        let offscreen_reels = ScreenNode {
            view_id: "com.instagram.android:id/root_clips_layout".to_owned(),
            visible_to_user: false,
            bounds: Some((-1080, 0, 0, 2400)),
            ..ScreenNode::default()
        };
        let feed_tab = ScreenNode {
            view_id: "com.instagram.android:id/feed_tab".to_owned(),
            selected: false,
            visible_to_user: true,
            bounds: Some((0, 2251, 216, 2357)),
            ..ScreenNode::default()
        };
        let direct_tab = ScreenNode {
            view_id: "com.instagram.android:id/direct_tab".to_owned(),
            selected: true,
            visible_to_user: true,
            bounds: Some((432, 2251, 648, 2357)),
            ..ScreenNode::default()
        };
        let direct_bar = ScreenNode {
            view_id: "com.instagram.android:id/direct_inbox_action_bar".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 126, 1080, 270)),
            ..ScreenNode::default()
        };
        let nodes = [offscreen_reels, feed_tab, direct_tab, direct_bar];
        let reels = GuardedSurfacePattern {
            key: "reels".to_owned(),
            match_view_ids: vec!["com.instagram.android:id/root_clips_layout".to_owned()],
            require_visible: true,
            ..GuardedSurfacePattern::default()
        };
        let direct = GuardedSurfacePattern {
            key: "direct".to_owned(),
            selected_view_ids: vec!["com.instagram.android:id/direct_tab".to_owned()],
            match_view_ids: vec!["com.instagram.android:id/direct_inbox_action_bar".to_owned()],
            exclude_view_ids: vec!["com.instagram.android:id/root_clips_layout".to_owned()],
            require_visible: true,
            ..GuardedSurfacePattern::default()
        };
        assert_eq!(matched_surfaces(&nodes, "", &[reels, direct]), ["direct"]);
    }

    #[test]
    fn exclude_view_ids_and_exclude_text_block_false_positives() {
        let explore_bar = ScreenNode {
            view_id: "com.instagram.android:id/explore_action_bar".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 126, 1080, 270)),
            ..ScreenNode::default()
        };
        let reels_viewer = ScreenNode {
            view_id: "com.instagram.android:id/root_clips_layout".to_owned(),
            text: "Reels".to_owned(),
            visible_to_user: true,
            bounds: Some((0, 0, 1080, 2251)),
            ..ScreenNode::default()
        };
        let explore_only = GuardedSurfacePattern {
            key: "explore".to_owned(),
            match_view_ids: vec!["com.instagram.android:id/explore_action_bar".to_owned()],
            exclude_view_ids: vec!["com.instagram.android:id/root_clips_layout".to_owned()],
            require_visible: true,
            ..GuardedSurfacePattern::default()
        };
        let no_reels_text = GuardedSurfacePattern {
            key: "no_reels".to_owned(),
            match_view_ids: vec!["com.instagram.android:id/explore_action_bar".to_owned()],
            exclude_text: vec!["reels".to_owned()],
            require_visible: true,
            ..GuardedSurfacePattern::default()
        };
        assert_eq!(
            matched_surfaces(
                std::slice::from_ref(&explore_bar),
                "",
                &[explore_only.clone(), no_reels_text.clone()]
            ),
            ["explore", "no_reels"]
        );
        assert_eq!(
            matched_surfaces(
                &[explore_bar, reels_viewer],
                "",
                &[explore_only, no_reels_text]
            ),
            Vec::<String>::new()
        );
    }

    #[test]
    fn matching_hide_rects_returns_visible_non_empty_bounds() {
        let nodes = [
            ScreenNode {
                view_id: "com.instagram.android:id/clips_tab".to_owned(),
                visible_to_user: true,
                bounds: Some((216, 2251, 432, 2357)),
                ..ScreenNode::default()
            },
            ScreenNode {
                view_id: "com.instagram.android:id/clips_tab".to_owned(),
                visible_to_user: false,
                bounds: Some((0, 0, 100, 100)),
                ..ScreenNode::default()
            },
            ScreenNode {
                view_id: "com.instagram.android:id/search_tab".to_owned(),
                visible_to_user: true,
                bounds: Some((648, 2251, 864, 2357)),
                ..ScreenNode::default()
            },
        ];
        let rects = matching_hide_rects(
            &nodes,
            &["com.instagram.android:id/clips_tab".to_owned()],
            true,
        );
        assert_eq!(rects, vec![(216, 2251, 432, 2357)]);
    }

    #[test]
    fn urls_and_web_prefixes_match_instagram_paths() {
        let bar = node(
            "https://www.instagram.com/reels/C8x123/?hl=en",
            "com.android.chrome:id/url_bar",
            "android.widget.EditText",
            false,
        );
        let urls = urls_from_screen(&[bar]);
        assert_eq!(
            urls,
            vec![("www.instagram.com".to_owned(), "/reels/c8x123/".to_owned())]
        );
        assert!(web_prefix_matches(
            &urls,
            &["instagram.com/reels".to_owned()]
        ));
        assert!(!web_prefix_matches(
            &urls,
            &["instagram.com/direct".to_owned()]
        ));
    }

    #[test]
    fn hidden_background_url_bar_is_ignored_when_visible_settings_ui_is_on_top() {
        let hidden_bar = ScreenNode {
            text: "reddit.com".to_owned(),
            view_id: "org.mozilla.fenix:id/mozac_browser_toolbar_url_view".to_owned(),
            class_name: "android.widget.TextView".to_owned(),
            visible_to_user: false,
            ..ScreenNode::default()
        };
        let visible_settings_title = ScreenNode {
            text: "Extensions".to_owned(),
            view_id: "org.mozilla.fenix:id/navigationToolbar".to_owned(),
            class_name: "android.widget.TextView".to_owned(),
            visible_to_user: true,
            ..ScreenNode::default()
        };
        assert_eq!(
            hosts_from_screen(&[hidden_bar.clone(), visible_settings_title.clone()]),
            Vec::<String>::new()
        );
        assert_eq!(
            urls_from_screen(&[hidden_bar, visible_settings_title]),
            Vec::<(String, String)>::new()
        );
    }
}
