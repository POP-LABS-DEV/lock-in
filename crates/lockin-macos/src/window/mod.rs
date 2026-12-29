//! Window identity, essentials, tracking, and actuation.

pub mod actuate;
pub mod eval;
pub mod respond;
pub mod track;

/// Frontmost window snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveWindow {
    pub address: String,
    pub app_id: String,
    pub raw_class: String,
    pub title: String,
    pub pid: Option<u32>,
}

/// Always-open Mac essentials. Never hide, quit, or overlay these.
pub const ESSENTIAL_APPS: &[&str] = &[
    "lockin",
    "chrisalexanderpop.lockin.app",
    "dev.lockin.v2",
    "dev.lockin.lockin",
    "com.lockin.macos",
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.loginwindow",
    "com.apple.systemuiserver",
    "com.apple.windowserver",
    "com.apple.WindowManager",
    "com.apple.controlcenter",
    "com.apple.notificationcenterui",
    "com.apple.Spotlight",
    "com.apple.systempreferences",
    "com.apple.Preferences",
    "com.apple.Terminal",
    "com.apple.ActivityMonitor",
    "com.apple.SecurityAgent",
    "com.apple.UserNotificationCenter",
    "com.apple.coreservices.uiagent",
    "com.apple.dock.extra",
];

/// Normalizes a bundle identifier or process name for policy matching.
#[must_use]
pub fn normalize_app_id(raw: &str) -> String {
    let trimmed = raw.trim();
    let no_desktop = trimmed.strip_suffix(".desktop").unwrap_or(trimmed);
    let no_app = no_desktop.strip_suffix(".app").unwrap_or(no_desktop);
    no_app.to_ascii_lowercase()
}

/// Bundle identifiers accepted by `osascript` actuation: `^[A-Za-z0-9._-]+$`.
#[must_use]
pub fn valid_bundle_id(bundle: &str) -> bool {
    !bundle.is_empty()
        && bundle.len() <= 255
        && bundle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

/// True when Lock-In must leave this app open.
#[must_use]
pub fn is_essential(app_id: &str) -> bool {
    let norm = normalize_app_id(app_id);
    ESSENTIAL_APPS
        .iter()
        .any(|safe| normalize_app_id(safe) == norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_bundle_ids() {
        assert_eq!(
            normalize_app_id("  com.google.Chrome  "),
            "com.google.chrome"
        );
        assert_eq!(normalize_app_id("Safari.app"), "safari");
        assert_eq!(normalize_app_id("Finder.desktop"), "finder");
    }

    #[test]
    fn essentials_include_finder_dock_and_lockin() {
        assert!(is_essential("com.apple.finder"));
        assert!(is_essential("com.apple.dock"));
        assert!(is_essential("com.apple.loginwindow"));
        assert!(is_essential("com.apple.SystemUIServer"));
        assert!(is_essential("chrisalexanderpop.lockin.app"));
        assert!(is_essential("com.apple.Terminal"));
        assert!(!is_essential("com.google.Chrome"));
        assert!(!is_essential("com.hnc.Discord"));
    }
}
