//! Browser VPN and proxy add-on destinations.
//!
//! The block applies only while `block_browser_vpn_extensions` is on, and only
//! to a browser process. Lock-In's own tunnel sockets are not browsers.

/// Host suffixes used by browser VPN and proxy add-ons.
const PROXY_SUFFIXES: &[&str] = &[
    "surfshark.com",
    "surfshark.net",
    "protonvpn.com",
    "protonvpn.ch",
    "nordvpn.com",
    "nordvpn.net",
    "windscribe.com",
    "expressvpn.com",
    "cyberghostvpn.com",
    "privateinternetaccess.com",
];

/// Android packages and Linux binary names that count as a browser.
/// Includes every `appIds` entry from `catalog/browsers.json`, plus the
/// desktop binary aliases the packet filter actually sees.
const BROWSER_IDS: &[&str] = &[
    "app.zen_browser.zen",
    "brave",
    "brave-browser",
    "chrome",
    "chromium",
    "chromium-browser",
    "com.android.chrome",
    "com.brave.Browser",
    "com.brave.browser",
    "com.chrome.beta",
    "com.chrome.dev",
    "com.cookiejarapps.android.smartcookieweb",
    "com.duckduckgo.mobile.android",
    "com.google.Chrome",
    "com.iode.firefox",
    "com.kiwibrowser.browser",
    "com.lemurbrowser.exts",
    "com.microsoft.Edge",
    "com.microsoft.emmx",
    "com.opera.Opera",
    "com.opera.browser",
    "com.qwant.liberty",
    "com.sec.android.app.sbrowser",
    "com.vivaldi.Vivaldi",
    "com.vivaldi.browser",
    "com.yandex.browser",
    "epiphany",
    "falkon",
    "firefox",
    "firefox-bin",
    "firefox-developer-edition",
    "firefox-esr",
    "firefox-nightly",
    "floorp",
    "google-chrome",
    "google-chrome-stable",
    "io.github.forkmaintainers.iceraven",
    "io.github.ungoogled_software.ungoogled_chromium",
    "io.gitlab.librewolf-community",
    "librewolf",
    "microsoft-edge",
    "microsoft-edge-stable",
    "msedge",
    "mullvad-browser",
    "net.quetta.browser",
    "net.waterfox.waterfox",
    "one.ablaze.floorp",
    "opera",
    "org.chromium.Chromium",
    "org.gnome.Epiphany",
    "org.gnu.icecat",
    "org.kde.falkon",
    "org.mozilla.fenix",
    "org.mozilla.fenix.debug",
    "org.mozilla.fenix.nightly",
    "org.mozilla.fennec",
    "org.mozilla.fennec_aurora",
    "org.mozilla.fennec_fdroid",
    "org.mozilla.firefox",
    "org.mozilla.firefox_beta",
    "org.mozilla.focus",
    "org.mozilla.focus.beta",
    "org.mozilla.focus.debug",
    "org.mozilla.focus.nightly",
    "org.mozilla.klar",
    "org.mozilla.reference.browser",
    "org.mozilla.reference.browser.debug",
    "org.qutebrowser.qutebrowser",
    "org.torproject.torbrowser",
    "org.torproject.torbrowser-launcher",
    "org.torproject.torbrowser_alpha",
    "qutebrowser",
    "site.mises.browser",
    "start-tor-browser",
    "tor-browser",
    "torbrowser",
    "ungoogled-chromium",
    "us.spotco.fennec_dos",
    "vivaldi",
    "vivaldi-bin",
    "vivaldi-stable",
    "waterfox",
    "zen",
    "zen-bin",
    "zen-browser",
];

/// True when `app_id` is a browser package or desktop binary.
#[must_use]
pub fn is_browser_app(app_id: &str) -> bool {
    let id = app_id.trim();
    if id.is_empty() {
        return false;
    }
    BROWSER_IDS
        .iter()
        .any(|known| id.eq_ignore_ascii_case(known))
}

/// True when `host` is a known browser VPN or proxy server name.
#[must_use]
pub fn is_browser_vpn_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    PROXY_SUFFIXES
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_and_proxy_names_match_suffixes() {
        assert!(is_browser_app("zen-bin"));
        assert!(is_browser_app("org.mozilla.firefox"));
        assert!(is_browser_app("org.mozilla.fennec_fdroid"));
        assert!(is_browser_app("com.duckduckgo.mobile.android"));
        assert!(!is_browser_app("lockind"));
        assert!(!is_browser_app("lockin"));
        assert!(!is_browser_app("curl"));
        assert!(is_browser_vpn_host("us-hou.prod.surfshark.com"));
        assert!(is_browser_vpn_host("Surfshark.com"));
        assert!(!is_browser_vpn_host("example.com"));
        assert!(!is_browser_vpn_host("notsurfshark.com"));
    }
}
