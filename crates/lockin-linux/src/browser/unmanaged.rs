//! Unmanaged Linux browser detection & zero-grace enforcement for privacy/bypass browsers
//! (Tor Browser, Mullvad Browser, qutebrowser, Falkon, Epiphany, Ungoogled Chromium, etc.).

use lockin_proto::browser::v1::{BrowserRegistrations, BrowserStatus};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

/// Canonical flow ID for the built-in "Browser extension" enforcement rule (matches Android).
pub const BROWSER_EXTENSION_FLOW_ID: &str = "browser-extension";

/// Returns true when the policy bundle requires the Lock-In browser extension — either via
/// `bundle.web.require_extension` OR via the enabled `browser-extension` rule flow.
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

/// Privacy / anonymizer browsers blocked with 0ms grace when `require_extension` is active.
pub const ZERO_GRACE_BROWSERS: &[&str] = &[
    "tor browser",
    "torbrowser",
    "tor-browser",
    "mullvad browser",
    "mullvad-browser",
    "mullvadbrowser",
];

/// Known Linux browsers that cannot load managed Lock-In extensions or are unmanaged.
pub const UNMANAGED_LINUX_BROWSERS: &[&str] = &[
    "epiphany",
    "org.gnome.epiphany",
    "qutebrowser",
    "org.qutebrowser.qutebrowser",
    "falkon",
    "org.kde.falkon",
    "midori",
    "nyxt",
    "surf",
    "luakit",
    "vimb",
    "dillo",
    "netsurf",
    "konqueror",
    "angelfish",
    "badwolf",
    "min",
    "ladybird",
    "vieb",
    "lynx",
    "w3m",
    "elinks",
    "links",
    "carbonyl",
    "thorium-browser",
    "helium",
    "waterfox",
    "floorp",
    "opera",
    "palemoon",
    "basilisk",
    "seamonkey",
    "mercury",
    "firedragon",
    "garuda-browser",
    "ungoogled-chromium",
];

/// Managed desktop browsers that MUST hold a live extension heartbeat when `require_extension` is on.
pub const MANAGED_LINUX_BROWSERS: &[&str] = &[
    "firefox",
    "firefox-esr",
    "firefox-developer-edition",
    "org.mozilla.firefox",
    "zen",
    "zen-browser",
    "zen-alpha",
    "zen-beta",
    "zen-twilight",
    "app.zen_browser.zen",
    "librewolf",
    "io.gitlab.librewolf-community",
    "chromium",
    "google-chrome",
    "google-chrome-stable",
    "google-chrome-beta",
    "google-chrome-unstable",
    "chrome",
    "brave-browser",
    "brave-browser-beta",
    "brave",
    "vivaldi-stable",
    "vivaldi",
    "microsoft-edge",
    "microsoft-edge-stable",
];

/// Action for an active browser window under the current policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserDisposition {
    NotABrowser,
    Allowed,
    BlockImmediate,
    BlockAfterGrace { grace_ms: i64 },
}

/// Startup grace window given to managed desktop browsers (Zen, Firefox, Chrome, Brave, etc.)
/// to install/unpack managed enterprise extensions and complete the native-host handshake.
pub const MANAGED_BROWSER_GRACE_MS: i64 = 25_000;

/// Maximum focused-awake elapsed time credited to a browser's extension grace timer
/// per tick. Bounds clock jumps when ticks are delayed.
pub const MAX_BROWSER_GRACE_STEP_MS: i64 = 2_000;

/// A gap larger than this between consecutive 1s grace ticks means the system suspended,
/// the event loop stalled, or focus left the browser — reset grace instead of closing
/// immediately on wake or reopen.
pub const BROWSER_GRACE_RESET_GAP_MS: i64 = 5_000;

/// Tracks focused-awake extension startup/reconnect grace for one active desktop browser.
///
/// Unlike a raw `now - started` wall-clock timestamp, this accumulates only real focused
/// awake ticks and resets on suspend gaps or focus loss so closing Zen on an empty workspace
/// or sleeping overnight never causes an instant kill on the next open.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BrowserGraceTracker {
    app_id: String,
    last_seen_ms: i64,
    elapsed_ms: i64,
}

impl BrowserGraceTracker {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.app_id.is_empty()
    }

    pub fn clear(&mut self) {
        self.app_id.clear();
        self.last_seen_ms = 0;
        self.elapsed_ms = 0;
    }

    /// Drops any tracked grace timer that belongs to a different browser.
    pub fn retain_app(&mut self, norm_app: &str) {
        if self.app_id != norm_app {
            self.clear();
        }
    }

    /// Advances the focused-awake grace timer for `norm_app` and returns accumulated ms.
    pub fn advance(&mut self, norm_app: &str, now_unix_ms: i64) -> i64 {
        if norm_app.is_empty() {
            self.clear();
            return 0;
        }
        if self.app_id != norm_app {
            self.app_id.clear();
            self.app_id.push_str(norm_app);
            self.last_seen_ms = now_unix_ms;
            self.elapsed_ms = 0;
            return 0;
        }
        let delta = now_unix_ms.saturating_sub(self.last_seen_ms);
        if delta <= 0 {
            return self.elapsed_ms;
        }
        if delta > BROWSER_GRACE_RESET_GAP_MS {
            self.last_seen_ms = now_unix_ms;
            self.elapsed_ms = 0;
            return 0;
        }
        self.elapsed_ms = self
            .elapsed_ms
            .saturating_add(delta.min(MAX_BROWSER_GRACE_STEP_MS));
        self.last_seen_ms = now_unix_ms;
        self.elapsed_ms
    }
}

/// How long a focus bounce during a close still counts as the same block.
///
/// Hyprland emits a burst of `activewindow` / `windowtitle` events while a window
/// is closing, and `lockind` also rechecks the focused window every second.
/// Each of those used to spawn a new desktop notification.
pub const BROWSER_BLOCK_NOTICE_GAP_MS: i64 = 8_000;

/// Remembers the last blocked browser we already told the user about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserNoticeGate {
    app_id: String,
    seen_at_ms: i64,
}

/// Returns true when a desktop toast should be shown for this blocked browser.
///
/// The same app stays quiet while it remains focused (the gate's last-seen time
/// refreshes on every check). A different app, or the same app after it has been
/// gone longer than [`BROWSER_BLOCK_NOTICE_GAP_MS`], notifies once.
#[must_use]
pub fn poll_browser_block_notice(
    gate: &mut Option<BrowserNoticeGate>,
    app_id: &str,
    now_unix_ms: i64,
) -> bool {
    let still_this_incident = gate.as_ref().is_some_and(|g| {
        g.app_id == app_id && now_unix_ms.saturating_sub(g.seen_at_ms) < BROWSER_BLOCK_NOTICE_GAP_MS
    });
    if still_this_incident {
        if let Some(g) = gate.as_mut() {
            g.seen_at_ms = now_unix_ms;
        }
        return false;
    }
    *gate = Some(BrowserNoticeGate {
        app_id: app_id.to_owned(),
        seen_at_ms: now_unix_ms,
    });
    true
}

/// While the session is locked, freeze (do not advance) browser-extension grace timers and
/// never close the focused browser for a missing/stale extension. Returns `true` when the
/// caller should skip browser close/cover for this tick.
///
/// Lockscreens (hyprlock) do not steal Hyprland `activewindow`, and Firefox/Zen often pause
/// extension heartbeats or drop the native-messaging port under the lock — that must not look
/// like "extension uninstalled."
#[must_use]
pub fn pause_browser_extension_enforcement(session_locked: bool) -> bool {
    session_locked
}

/// True when a browser window title shows an internal extension/policy configuration page
/// so the user is never closed out while inspecting or enabling the Lock-In extension.
#[must_use]
pub fn is_browser_setup_title(title: &str) -> bool {
    let lower = title.trim().to_ascii_lowercase();
    lower.contains("about:addons")
        || lower.contains("about:policies")
        || lower.contains("add-ons manager")
        || lower.contains("chrome://extensions")
        || lower.contains("chrome://policy")
        || lower.starts_with("extensions")
        || lower.contains("— extensions")
        || lower.contains("- extensions")
        || lower.contains("– extensions")
        || lower.contains("policies —")
        || lower.contains("policies -")
}

/// Evaluates whether `app_id` is an unmanaged or disconnected browser that must be closed/covered.
#[must_use]
pub fn evaluate_browser_window(
    app_id: &str,
    require_extension: bool,
    registrations_bytes: &[u8],
) -> BrowserDisposition {
    let norm = app_id.trim().to_ascii_lowercase();
    if ZERO_GRACE_BROWSERS.contains(&norm.as_str()) {
        return if require_extension {
            BrowserDisposition::BlockImmediate
        } else {
            BrowserDisposition::Allowed
        };
    }
    if UNMANAGED_LINUX_BROWSERS.contains(&norm.as_str()) {
        return if require_extension {
            BrowserDisposition::BlockImmediate
        } else {
            BrowserDisposition::Allowed
        };
    }
    if !MANAGED_LINUX_BROWSERS.contains(&norm.as_str()) {
        return BrowserDisposition::NotABrowser;
    }
    if !require_extension {
        return BrowserDisposition::Allowed;
    }
    let regs = BrowserRegistrations::decode(registrations_bytes).unwrap_or_default();
    let connected = regs.browsers.iter().any(|b| {
        b.status == i32::from(BrowserStatus::Connected)
            && (b.app_id == norm || same_browser_family(&b.app_id, &norm))
    });
    if connected {
        BrowserDisposition::Allowed
    } else {
        BrowserDisposition::BlockAfterGrace {
            grace_ms: MANAGED_BROWSER_GRACE_MS,
        }
    }
}

fn browser_family(s: &str) -> &str {
    if s.contains("firefox") {
        "firefox"
    } else if s.contains("zen") {
        "zen"
    } else if s.contains("librewolf") {
        "librewolf"
    } else if s.contains("brave") {
        "brave"
    } else if s.contains("vivaldi") {
        "vivaldi"
    } else if s.contains("edge") {
        "edge"
    } else if s.contains("chrome") {
        "chrome"
    } else if s.contains("chromium") {
        "chromium"
    } else {
        s
    }
}

fn same_browser_family(a: &str, b: &str) -> bool {
    browser_family(a) == browser_family(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::browser::v1::BrowserRegistration;

    #[test]
    fn tor_browser_is_immediate_and_connected_firefox_is_allowed() {
        assert_eq!(
            evaluate_browser_window("tor-browser", true, &[]),
            BrowserDisposition::BlockImmediate
        );
        let regs = BrowserRegistrations {
            browsers: vec![BrowserRegistration {
                app_id: "firefox".to_owned(),
                status: i32::from(BrowserStatus::Connected),
                ..BrowserRegistration::default()
            }],
        }
        .encode_to_vec();
        assert_eq!(
            evaluate_browser_window("org.mozilla.firefox", true, &regs),
            BrowserDisposition::Allowed
        );
        assert!(matches!(
            evaluate_browser_window("brave-browser", true, &regs),
            BrowserDisposition::BlockAfterGrace { .. }
        ));
        assert!(matches!(
            evaluate_browser_window("zen", true, &regs),
            BrowserDisposition::BlockAfterGrace { .. }
        ));
        assert!(matches!(
            evaluate_browser_window("google-chrome", true, &regs),
            BrowserDisposition::BlockAfterGrace { .. }
        ));
    }

    #[test]
    fn browser_block_notice_fires_once_across_a_close_burst() {
        let mut gate = None;
        assert!(poll_browser_block_notice(&mut gate, "tor browser", 1_000));
        // Focus/title events plus the 1s recheck while the window is still closing.
        for at in [1_050, 2_000, 3_000, 8_000] {
            assert!(
                !poll_browser_block_notice(&mut gate, "tor browser", at),
                "repeat at {at}"
            );
        }
        // A different unmanaged browser is its own incident.
        assert!(poll_browser_block_notice(&mut gate, "qutebrowser", 8_100));
        // Coming back after the gap is a new incident.
        assert!(poll_browser_block_notice(
            &mut gate,
            "tor browser",
            8_100 + BROWSER_BLOCK_NOTICE_GAP_MS
        ));
        // Sitting on it keeps refreshing the incident, so the 1s recheck stays quiet.
        assert!(!poll_browser_block_notice(
            &mut gate,
            "tor browser",
            8_100 + BROWSER_BLOCK_NOTICE_GAP_MS + 1_000
        ));
    }

    #[test]
    fn pause_browser_extension_enforcement_only_when_locked() {
        assert!(pause_browser_extension_enforcement(true));
        assert!(!pause_browser_extension_enforcement(false));
    }

    #[test]
    fn require_browser_extension_checks_both_web_config_and_flow() {
        let mut bundle = PolicyBundle::default();
        assert!(!require_browser_extension(&bundle));

        bundle.flows.push(lockin_proto::policy::v1::Flow {
            id: BROWSER_EXTENSION_FLOW_ID.to_owned(),
            enabled: true,
            ..lockin_proto::policy::v1::Flow::default()
        });
        assert!(require_browser_extension(&bundle));

        bundle.flows[0].enabled = false;
        assert!(!require_browser_extension(&bundle));

        bundle.web = Some(lockin_proto::builtin::v1::WebConfig {
            require_extension: true,
            ..lockin_proto::builtin::v1::WebConfig::default()
        });
        assert!(require_browser_extension(&bundle));
    }

    #[test]
    fn browser_grace_resets_after_clear_or_suspend_gap_and_expires_on_real_focus() {
        let mut grace = BrowserGraceTracker::default();
        assert!(grace.is_empty());

        // Zen disconnects while closing; workspace then goes empty (clear).
        assert_eq!(grace.advance("zen", 10_000), 0);
        assert!(!grace.is_empty());
        grace.clear();
        assert!(grace.is_empty());

        // Reopening Zen 6 hours later starts fresh at 0ms instead of insta-closing.
        let six_hours_later = 10_000 + 22_068_455;
        assert_eq!(grace.advance("zen", six_hours_later), 0);

        // Even without clear(), a suspend/sleep jump (> 5s) resets grace to 0ms.
        let after_sleep = six_hours_later + 3_600_000;
        assert_eq!(grace.advance("zen", after_sleep), 0);

        // 25 real focused awake 1s ticks DO reach MANAGED_BROWSER_GRACE_MS.
        let mut t = after_sleep;
        for _ in 0..24 {
            t += 1_000;
            assert!(grace.advance("zen", t) < MANAGED_BROWSER_GRACE_MS);
        }
        t += 1_000;
        assert_eq!(grace.advance("zen", t), MANAGED_BROWSER_GRACE_MS);

        // Switching to another app clears the previous browser's grace.
        grace.retain_app("kitty");
        assert!(grace.is_empty());
    }
}
