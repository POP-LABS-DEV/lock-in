//! Unmanaged and catalog Mac browsers.

use lockin_proto::browser::v1::{BrowserRegistrations, BrowserStatus};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

/// Built-in browser-extension flow id.
pub const BROWSER_EXTENSION_FLOW_ID: &str = "browser-extension";
/// Grace for a managed browser to finish the native-host handshake.
pub const MANAGED_BROWSER_GRACE_MS: i64 = 25_000;

/// Catalog browsers that can load the Lock-In extension.
pub const MANAGED_MAC_BROWSERS: &[&str] = &[
    "com.google.chrome",
    "com.google.chrome.canary",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "com.brave.browser",
    "com.microsoft.edgemac",
    "org.chromium.chromium",
    "com.vivaldi.vivaldi",
    "com.apple.safari",
    "company.thebrowser.browser",
];

/// Browsers that cannot load the extension.
pub const UNMANAGED_MAC_BROWSERS: &[&str] = &[
    "org.torproject.torbrowser",
    "net.mullvad.mullvadbrowser",
    "com.operasoftware.opera",
    "com.operasoftware.operagx",
];

/// Disposition for a focused browser window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserDisposition {
    NotABrowser,
    Allowed,
    BlockImmediate,
    BlockAfterGrace { grace_ms: i64 },
}

/// True when policy requires the extension.
#[must_use]
pub fn require_browser_extension(bundle: &PolicyBundle) -> bool {
    if bundle.web.as_ref().is_some_and(|w| w.require_extension) {
        return true;
    }
    bundle.flows.iter().any(|f| {
        f.enabled
            && (f.id == BROWSER_EXTENSION_FLOW_ID
                || f.tags.iter().any(|t| t == BROWSER_EXTENSION_FLOW_ID))
    })
}

/// Evaluate a focused Mac browser.
#[must_use]
pub fn evaluate_browser_window(
    app_id: &str,
    require_extension: bool,
    registrations_bytes: &[u8],
) -> BrowserDisposition {
    let norm = app_id.trim().to_ascii_lowercase();
    if UNMANAGED_MAC_BROWSERS.contains(&norm.as_str()) {
        return if require_extension {
            BrowserDisposition::BlockImmediate
        } else {
            BrowserDisposition::Allowed
        };
    }
    if !MANAGED_MAC_BROWSERS.contains(&norm.as_str()) {
        return BrowserDisposition::NotABrowser;
    }
    if !require_extension {
        return BrowserDisposition::Allowed;
    }
    let regs = BrowserRegistrations::decode(registrations_bytes).unwrap_or_default();
    let connected = regs.browsers.iter().any(|b| {
        b.status == i32::from(BrowserStatus::Connected) && b.app_id.eq_ignore_ascii_case(&norm)
    });
    if connected {
        BrowserDisposition::Allowed
    } else {
        BrowserDisposition::BlockAfterGrace {
            grace_ms: MANAGED_BROWSER_GRACE_MS,
        }
    }
}

/// Setup pages stay open so the user can install the extension.
#[must_use]
pub fn is_browser_setup_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    lower == "about:addons"
        || lower.starts_with("about:addons")
        || lower.contains("chrome://extensions")
        || lower.contains("safari extensions")
        || lower == "extensions"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_without_heartbeat_waits_then_blocks() {
        match evaluate_browser_window("com.google.chrome", true, &[]) {
            BrowserDisposition::BlockAfterGrace { grace_ms } => {
                assert_eq!(grace_ms, MANAGED_BROWSER_GRACE_MS);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            evaluate_browser_window("org.torproject.torbrowser", true, &[]),
            BrowserDisposition::BlockImmediate
        );
        assert_eq!(
            evaluate_browser_window("com.apple.finder", true, &[]),
            BrowserDisposition::NotABrowser
        );
        assert!(is_browser_setup_title("chrome://extensions"));
        assert!(is_browser_setup_title("Extensions"));
        assert!(!is_browser_setup_title("My extensions wishlist"));
        assert!(!is_browser_setup_title("extensions - download more"));
    }
}
