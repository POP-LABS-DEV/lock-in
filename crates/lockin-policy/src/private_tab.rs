//! Private-tab handoff for a browser another app is about to open.
//!
//! Firefox accepts `private_browsing_mode` from another app. Chrome ignores its
//! incognito extra unless Chrome itself sent it, so that case is a recorded
//! limit: no extra, and the private switch stays off. This module does not
//! read the screen, the catalog file, or an in-app web view.

/// Intent extra Firefox honors when another app asks for a private tab.
pub const FIREFOX_PRIVATE_EXTRA: &str = "private_browsing_mode";

// Android packages whose catalog `privateTab` accepts that extra.
// `org.mozilla.firefox` is also a Linux catalog id. The handoff here is the
// Android boolean extra. Linux `firefox --private-window` is not this decision.
const FIREFOX_PACKAGES: &[&str] = &[
    "org.mozilla.firefox",
    "org.mozilla.firefox_beta",
    "org.mozilla.fenix",
    "org.mozilla.fennec_fdroid",
    "io.github.forkmaintainers.iceraven",
    "org.torproject.torbrowser",
];

// Catalog entries that name an incognito extra and set `acceptedFromOtherApps` false.
// Chromium is absent: a private request there is `NotSupported`, not this limit.
const CHROME_PACKAGES: &[&str] = &["com.android.chrome", "google-chrome", "com.google.Chrome"];

/// Boolean intent extra attached to the browser handoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivateBrowsingExtra {
    pub name: &'static str,
    pub value: bool,
}

/// Why the handoff did not open a private tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateTabLimit {
    /// The flow did not ask for a private tab.
    NotRequested,
    /// This browser has no private handoff Lock-In can ask for.
    NotSupported,
    /// Chrome ignores its incognito extra unless the sender is Chrome.
    /// The private switch stays off. This is not a successful private launch.
    ChromeIgnoresOtherApps,
}

impl PrivateTabLimit {
    /// Stable record id. Callers map this onto their own copy.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::NotRequested => "not_requested",
            Self::NotSupported => "not_supported",
            Self::ChromeIgnoresOtherApps => "chrome_ignores_other_apps",
        }
    }
}

/// Firefox launch extra, or a recorded limit with no private extra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateTabOutcome {
    Launch(PrivateBrowsingExtra),
    Limit(PrivateTabLimit),
}

impl PrivateTabOutcome {
    /// Extra to put on the handoff. Absent for every limit, including Chrome.
    #[must_use]
    pub const fn extra(self) -> Option<PrivateBrowsingExtra> {
        match self {
            Self::Launch(extra) => Some(extra),
            Self::Limit(_) => None,
        }
    }

    /// Recorded limit. Absent when Firefox is actually launching a private tab.
    #[must_use]
    pub const fn limit(self) -> Option<PrivateTabLimit> {
        match self {
            Self::Launch(_) => None,
            Self::Limit(limit) => Some(limit),
        }
    }

    /// True only when the handoff includes Firefox's private extra set to true.
    #[must_use]
    pub const fn launched_private(self) -> bool {
        matches!(self, Self::Launch(PrivateBrowsingExtra { value: true, .. }))
    }

    /// The private switch. It stays off for every recorded limit.
    #[must_use]
    pub const fn switch_on(self) -> bool {
        self.launched_private()
    }
}

/// `asked_for_private` is what the flow asked for.
///
/// Firefox then gets [`FIREFOX_PRIVATE_EXTRA`] `= true`. Chrome, when the flow
/// asked, returns [`PrivateTabLimit::ChromeIgnoresOtherApps`] and no incognito
/// extra. The switch stays off. That limit is not a private launch. Any other
/// package gets no extra: [`PrivateTabLimit::NotRequested`] when the flow did
/// not ask, and [`PrivateTabLimit::NotSupported`] when it did.
#[must_use]
pub fn private_tab(browser_package_id: &str, asked_for_private: bool) -> PrivateTabOutcome {
    if !asked_for_private {
        return PrivateTabOutcome::Limit(PrivateTabLimit::NotRequested);
    }
    if listed(browser_package_id, FIREFOX_PACKAGES) {
        return PrivateTabOutcome::Launch(PrivateBrowsingExtra {
            name: FIREFOX_PRIVATE_EXTRA,
            value: true,
        });
    }
    if listed(browser_package_id, CHROME_PACKAGES) {
        return PrivateTabOutcome::Limit(PrivateTabLimit::ChromeIgnoresOtherApps);
    }
    PrivateTabOutcome::Limit(PrivateTabLimit::NotSupported)
}

fn listed(package_id: &str, ids: &[&str]) -> bool {
    ids.contains(&package_id)
}

/// Command-line argv for opening `url` in a private window on Linux desktop browsers.
#[must_use]
pub fn linux_private_tab_argv(browser_app_id: &str, url: &str) -> Option<Vec<String>> {
    let id = browser_app_id.trim().to_ascii_lowercase();
    let (bin, flag) = match id.as_str() {
        "firefox"
        | "firefox-esr"
        | "firefox-developer-edition"
        | "firefox-nightly"
        | "org.mozilla.firefox" => ("firefox", "--private-window"),
        "zen" | "zen-browser" | "zen-bin" | "app.zen_browser.zen" => {
            ("zen-browser", "--private-window")
        }
        "librewolf" | "io.gitlab.librewolf-community" => ("librewolf", "--private-window"),
        "floorp" | "one.ablaze.floorp" => ("floorp", "--private-window"),
        "waterfox" | "net.waterfox.waterfox" => ("waterfox", "--private-window"),
        "chromium" | "chromium-browser" | "org.chromium.chromium" => ("chromium", "--incognito"),
        "ungoogled-chromium" | "io.github.ungoogled_software.ungoogled_chromium" => {
            ("ungoogled-chromium", "--incognito")
        }
        "google-chrome" | "google-chrome-stable" | "com.google.chrome" => {
            ("google-chrome-stable", "--incognito")
        }
        "brave" | "brave-browser" | "com.brave.browser" => ("brave", "--incognito"),
        "vivaldi" | "vivaldi-stable" | "com.vivaldi.vivaldi" => ("vivaldi-stable", "--incognito"),
        "microsoft-edge" | "microsoft-edge-stable" | "com.microsoft.edge" => {
            ("microsoft-edge-stable", "--inprivate")
        }
        _ => return None,
    };
    Some(vec![bin.to_owned(), flag.to_owned(), url.to_owned()])
}

#[cfg(test)]
mod tests {
    use super::{
        CHROME_PACKAGES, FIREFOX_PACKAGES, FIREFOX_PRIVATE_EXTRA, PrivateBrowsingExtra,
        PrivateTabLimit, PrivateTabOutcome, private_tab,
    };

    fn firefox_launch() -> PrivateTabOutcome {
        PrivateTabOutcome::Launch(PrivateBrowsingExtra {
            name: FIREFOX_PRIVATE_EXTRA,
            value: true,
        })
    }

    #[test]
    fn private_tab_firefox() {
        let outcome = private_tab("org.mozilla.firefox", true);
        assert_eq!(outcome, firefox_launch());
        assert_eq!(
            outcome.extra().map(|extra| (extra.name, extra.value)),
            Some(("private_browsing_mode", true))
        );
        assert!(outcome.launched_private());
        assert!(outcome.switch_on());
        assert_eq!(outcome.limit(), None);
        for package_id in FIREFOX_PACKAGES {
            assert_eq!(
                private_tab(package_id, true),
                firefox_launch(),
                "{package_id}"
            );
        }
    }

    #[test]
    fn private_tab_chrome() {
        let outcome = private_tab("com.android.chrome", true);
        assert_eq!(
            outcome,
            PrivateTabOutcome::Limit(PrivateTabLimit::ChromeIgnoresOtherApps)
        );
        assert_eq!(outcome.extra(), None);
        assert!(!outcome.launched_private());
        assert!(!outcome.switch_on());
        assert_eq!(
            outcome.limit().map(PrivateTabLimit::token),
            Some("chrome_ignores_other_apps")
        );
        for package_id in CHROME_PACKAGES {
            let decided = private_tab(package_id, true);
            assert_eq!(
                decided.limit(),
                Some(PrivateTabLimit::ChromeIgnoresOtherApps),
                "{package_id}"
            );
            assert_eq!(decided.extra(), None, "{package_id}");
            assert!(!decided.launched_private(), "{package_id}");
        }
    }

    #[test]
    fn private_not_asked_records_not_requested() {
        for package_id in FIREFOX_PACKAGES
            .iter()
            .chain(CHROME_PACKAGES.iter())
            .copied()
            .chain(["com.brave.browser", "firefox", ""])
        {
            let outcome = private_tab(package_id, false);
            assert_eq!(
                outcome,
                PrivateTabOutcome::Limit(PrivateTabLimit::NotRequested),
                "{package_id}"
            );
            assert_eq!(outcome.extra(), None, "{package_id}");
            assert!(!outcome.switch_on(), "{package_id}");
            assert_eq!(
                outcome.limit().map(PrivateTabLimit::token),
                Some("not_requested"),
                "{package_id}"
            );
        }
    }

    #[test]
    fn unknown_browser_records_not_supported() {
        for package_id in [
            "com.brave.browser",
            "com.sec.android.app.sbrowser",
            "com.kiwibrowser.browser",
            "chromium",
            "org.chromium.Chromium",
            "firefox",
            "com.chrome.beta",
            "org.mozilla.firefox.debug",
            "",
        ] {
            let outcome = private_tab(package_id, true);
            assert_eq!(
                outcome,
                PrivateTabOutcome::Limit(PrivateTabLimit::NotSupported),
                "{package_id}"
            );
            assert_eq!(outcome.extra(), None, "{package_id}");
            assert!(!outcome.launched_private(), "{package_id}");
            assert!(!outcome.switch_on(), "{package_id}");
            assert_eq!(
                outcome.limit().map(PrivateTabLimit::token),
                Some("not_supported"),
                "{package_id}"
            );
        }
    }
}
