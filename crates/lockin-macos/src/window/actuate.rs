//! Hide or quit a blocked Mac app. Does not freeze processes.

use std::process::Command;

use super::{is_essential, normalize_app_id, valid_bundle_id};

/// What the daemon did to the blocked app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actuation {
    None,
    Hidden,
    Quit,
}

/// Hide `app_id` when it is not essential. Falls back to quit on hard blocks.
#[must_use]
pub fn hide_or_quit(app_id: &str, quit: bool) -> Actuation {
    if is_essential(app_id) {
        return Actuation::None;
    }
    let bundle = normalize_app_id(app_id);
    if !valid_bundle_id(&bundle) {
        return Actuation::None;
    }
    if quit && quit_bundle(&bundle) {
        return Actuation::Quit;
    }
    if hide_bundle(&bundle) {
        Actuation::Hidden
    } else {
        Actuation::None
    }
}

fn hide_bundle(bundle: &str) -> bool {
    // Pass the bundle as argv so AppleScript never interpolates untrusted text.
    const SCRIPT: &str = r#"on run argv
  set bundleId to item 1 of argv
  tell application "System Events" to set visible of (first process whose bundle identifier is bundleId) to false
end run"#;
    Command::new("osascript")
        .args(["-e", SCRIPT, "--", bundle])
        .status()
        .is_ok_and(|s| s.success())
}

fn quit_bundle(bundle: &str) -> bool {
    const SCRIPT: &str = r"on run argv
  tell application id (item 1 of argv) to quit
end run";
    Command::new("osascript")
        .args(["-e", SCRIPT, "--", bundle])
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_actuates_essentials() {
        assert_eq!(hide_or_quit("com.apple.finder", true), Actuation::None);
        assert_eq!(hide_or_quit("com.apple.dock", false), Actuation::None);
        assert_eq!(
            hide_or_quit("chrisalexanderpop.lockin.app", true),
            Actuation::None
        );
    }

    #[test]
    fn rejects_bundle_ids_outside_the_allowlist() {
        assert!(!valid_bundle_id("com.evil.app\" to quit"));
        assert!(!valid_bundle_id("../Safari"));
        assert!(!valid_bundle_id("com.apple.Safari; rm"));
        assert!(valid_bundle_id("com.apple.Safari"));
        assert_eq!(hide_or_quit("com.evil.app\"", true), Actuation::None);
    }
}
