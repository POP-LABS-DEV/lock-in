//! Address-bar view ids shared by companion URL walk and builtin host extraction.
//!
//! Catalog companions declare the same needles in `catalog/extensions.json`. Keep this list
//! and [`crate::screen::hosts_from_nodes`] in sync with that file, not a third Kotlin copy
//! of Mozilla ids beyond the capture fast-path.

/// 19 Mozilla-authored builds that match title, origin, edit, `toolbar_text`, and `url_bar_title`.
pub const MOZILLA_PACKAGES: &[&str] = &[
    "org.mozilla.firefox",
    "org.mozilla.firefox_beta",
    "org.mozilla.fenix",
    "org.mozilla.fenix.debug",
    "org.mozilla.fenix.nightly",
    "org.mozilla.fennec",
    "org.mozilla.fennec_aurora",
    "org.mozilla.fennec_fdroid",
    "org.mozilla.focus",
    "org.mozilla.focus.beta",
    "org.mozilla.focus.debug",
    "org.mozilla.focus.nightly",
    "org.mozilla.klar",
    "org.mozilla.reference.browser",
    "org.mozilla.reference.browser.debug",
    "org.torproject.torbrowser",
    "org.torproject.torbrowser_alpha",
    "org.gnu.icecat",
    "us.spotco.fennec_dos",
];

/// Address-bar resource names keyed by companion extension id.
/// A needle that contains `/` is matched as a substring.
pub const URL_BARS: &[(&str, &[&str])] = &[
    (
        "lockin.user.browser.firefox",
        &[
            "mozac_browser_toolbar_url_view",
            "mozac_browser_toolbar_title_view",
            "mozac_browser_toolbar_origin_view",
            "mozac_browser_toolbar_edit_url_view",
            "toolbar_text",
            "url_bar_title",
            "ADDRESSBAR_URL_BOX",
        ],
    ),
    ("lock-in.extension.browser.chromium", &["url_bar"]),
    (
        "lock-in.extension.browser.samsung",
        &["location_bar_edit_text"],
    ),
    ("lock-in.extension.browser.opera", &["url_field"]),
    ("lock-in.extension.browser.opera-touch", &["addressbarEdit"]),
    (
        "lock-in.extension.browser.duckduckgo",
        &["omnibarTextInput", "omnibarTextInputBottom"],
    ),
    (
        "lock-in.extension.browser.jelly",
        // The text field. `url` and `search_bar` are other widgets in this package.
        &["org.lineageos.jelly:id/autoCompleteTextView"],
    ),
];

/// True when this view id is an address bar for the given needle.
#[must_use]
pub fn view_matches(view_id: &str, needle: &str) -> bool {
    if view_id.is_empty() || needle.is_empty() {
        return false;
    }
    if needle == "toolbar_text" {
        let pkg = view_id.split(':').next().unwrap_or_default();
        return MOZILLA_PACKAGES.contains(&pkg)
            && view_id.rsplit('/').next() == Some("toolbar_text");
    }
    if needle == "url_bar_title" {
        let pkg = view_id.split(':').next().unwrap_or_default();
        return (MOZILLA_PACKAGES.contains(&pkg) || pkg == "com.qwant.liberty")
            && view_id.rsplit('/').next() == Some("url_bar_title");
    }
    if needle.contains('/') {
        return view_id.contains(needle);
    }
    view_id.rsplit('/').next() == Some(needle)
}

/// True when [`view_id`] matches any published companion address-bar needle.
#[must_use]
pub fn is_url_bar_view_id(view_id: &str) -> bool {
    URL_BARS
        .iter()
        .any(|(_, needles)| needles.iter().any(|needle| view_matches(view_id, needle)))
}
