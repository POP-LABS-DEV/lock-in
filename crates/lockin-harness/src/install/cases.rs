//! One host case per install-gate checklist row.

use lockin_proto::network::v1::NetworkMode;
use lockin_proto::policy::v1::Decision;

use super::{Catalog, Expect, Hit, InstallLine, InstalledApp, Probe, expect, line, open_probe};

pub(super) const FIREFOX: &str = "org.mozilla.firefox";
const FIREFOX_BETA: &str = "org.mozilla.firefox_beta";
const EDGE: &str = "com.microsoft.emmx";
const CHROME: &str = "com.android.chrome";
const WEBAPK: &str = "org.chromium.webapk.a";
const AT: i64 = 1_700_000_000_000;

const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";

pub(super) fn install_catalog(catalog: &Catalog) -> InstallLine {
    let id = "install-catalog";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    let blocked = probe.on_install(&app(FIREFOX_BETA, AT, ""));
    let beta_selectors = selectors(FIREFOX_BETA, "", true);
    let beta_tamper = tamper_id(FIREFOX_BETA, AT);
    misses.extend(expect(
        blocked.as_ref(),
        "beta install",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &beta_selectors,
            tamper_id: &beta_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 1,
        },
    ));
    // BrowserWelcome is the extension's first connected hello.
    let welcomed = probe.on_hello(FIREFOX_BETA, "1.2.3", AT + 500);
    let beta_app = selectors(FIREFOX_BETA, "", false);
    misses.extend(expect(
        welcomed.as_ref(),
        "beta welcome",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &beta_app,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    let user_blocked = probe.on_install(&app(FIREFOX, AT + 800, ""));
    let firefox_missing = selectors(FIREFOX, "", true);
    let firefox_tamper = tamper_id(FIREFOX, AT + 800);
    misses.extend(expect(
        user_blocked.as_ref(),
        "firefox install",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &firefox_missing,
            tamper_id: &firefox_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 2,
        },
    ));
    let user_connected = probe.on_hello(FIREFOX, "1.2.3", AT + 900);
    let firefox_app = selectors(FIREFOX, "", false);
    misses.extend(expect(
        user_connected.as_ref(),
        "firefox welcome",
        &Expect {
            decision: Decision::Block,
            flow: "firefox-app",
            selectors: &firefox_app,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    let again = probe.on_install(&app(FIREFOX, AT + 1_000, ""));
    misses.extend(expect(
        again.as_ref(),
        "firefox install after welcome",
        &Expect {
            decision: Decision::Block,
            flow: "firefox-app",
            selectors: &firefox_app,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    line(id, &misses)
}

pub(super) fn browser_no_extension(catalog: &Catalog) -> InstallLine {
    let id = "browser-no-extension";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    let first = probe.on_install(&app(EDGE, AT, ""));
    let edge_missing = selectors(EDGE, "", true);
    let first_tamper = tamper_id(EDGE, AT);
    misses.extend(expect(
        first.as_ref(),
        "edge install",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &edge_missing,
            tamper_id: &first_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 1,
        },
    ));
    let second = probe.on_install(&app(EDGE, AT + 100, ""));
    let second_tamper = tamper_id(EDGE, AT + 100);
    misses.extend(expect(
        second.as_ref(),
        "edge install again",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &edge_missing,
            tamper_id: &second_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 2,
        },
    ));
    let welcomed = probe.on_hello(EDGE, "9", AT + 200);
    let edge_app = selectors(EDGE, "", false);
    misses.extend(expect(
        welcomed.as_ref(),
        "edge welcome",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &edge_app,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    let after = probe.on_install(&app(EDGE, AT + 300, ""));
    misses.extend(expect(
        after.as_ref(),
        "edge install after welcome",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &edge_app,
            tamper_id: "",
            status: "BROWSER_STATUS_CONNECTED",
            log_seq: 0,
        },
    ));
    let chrome = probe.on_install(&InstalledApp {
        app_id: CHROME,
        at: AT + 400,
        browser_like: true,
        host: "",
    });
    let chrome_app = selectors(CHROME, "", false);
    misses.extend(expect(
        chrome.as_ref(),
        "chrome install",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &chrome_app,
            tamper_id: "",
            status: "BROWSER_STATUS_FALLBACK",
            log_seq: 0,
        },
    ));
    line(id, &misses)
}

pub(super) fn pwa_install(catalog: &Catalog) -> InstallLine {
    let id = "pwa-install";
    let mut probe = open_probe(catalog);
    let mut misses = Vec::new();
    let reddit = probe.on_install(&InstalledApp {
        app_id: WEBAPK,
        at: AT,
        browser_like: false,
        host: "HTTPS://user:pass@Old.Reddit.com:443/r/pics?x=1",
    });
    let reddit_selectors = selectors(WEBAPK, "old.reddit.com", false);
    misses.extend(expect(
        reddit.as_ref(),
        "reddit site",
        &Expect {
            decision: Decision::Block,
            flow: "reddit",
            selectors: &reddit_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
    let other = probe.on_install(&InstalledApp {
        app_id: WEBAPK,
        at: AT + 50,
        browser_like: false,
        host: "https://notreddit.com/r/pics",
    });
    let other_selectors = selectors(WEBAPK, "notreddit.com", false);
    misses.extend(expect(
        other.as_ref(),
        "other site",
        &Expect {
            decision: Decision::Allow,
            flow: "",
            selectors: &other_selectors,
            tamper_id: "",
            status: "",
            log_seq: 0,
        },
    ));
    line(id, &misses)
}

pub(super) fn browser_fallback(catalog: &Catalog) -> InstallLine {
    let mut misses = Vec::new();
    let mut chrome = open_probe(catalog);
    chrome_case(
        &mut misses,
        &mut chrome,
        ChromeCase {
            mode: NetworkMode::DnsOnly,
            require_full_vpn: false,
            screen_watch_down: false,
            at: AT,
            label: "setting off, dns-only, screen watch on",
            decision: Decision::Allow,
            headline: "",
        },
    );
    chrome_case(
        &mut misses,
        &mut chrome,
        ChromeCase {
            mode: NetworkMode::DnsOnly,
            require_full_vpn: false,
            screen_watch_down: true,
            at: AT + 10,
            label: "setting off, screen watch off",
            decision: Decision::Block,
            headline: "Screen watch is off",
        },
    );
    chrome_case(
        &mut misses,
        &mut chrome,
        ChromeCase {
            mode: NetworkMode::DnsOnly,
            require_full_vpn: true,
            screen_watch_down: false,
            at: AT + 20,
            label: "setting on, dns-only",
            decision: Decision::Block,
            headline: "Full VPN is off",
        },
    );
    chrome_case(
        &mut misses,
        &mut chrome,
        ChromeCase {
            mode: NetworkMode::FullVpn,
            require_full_vpn: true,
            screen_watch_down: false,
            at: AT + 30,
            label: "setting on, full vpn, screen watch on",
            decision: Decision::Allow,
            headline: "",
        },
    );
    chrome_case(
        &mut misses,
        &mut chrome,
        ChromeCase {
            mode: NetworkMode::FullVpn,
            require_full_vpn: true,
            screen_watch_down: true,
            at: AT + 40,
            label: "setting on, screen watch off",
            decision: Decision::Block,
            headline: "Screen watch is off",
        },
    );
    edge_case(&mut misses, catalog);
    line("browser-fallback", &misses)
}

#[derive(Clone, Copy)]
struct ChromeCase {
    mode: NetworkMode,
    require_full_vpn: bool,
    screen_watch_down: bool,
    at: i64,
    label: &'static str,
    decision: Decision,
    headline: &'static str,
}

fn chrome_case(misses: &mut Vec<String>, probe: &mut Probe, case: ChromeCase) {
    probe.configure(case.mode, case.require_full_vpn, case.screen_watch_down);
    let hit = probe.on_install(&app(CHROME, case.at, ""));
    let chrome_app = selectors(CHROME, "", false);
    misses.extend(expect(
        hit.as_ref(),
        case.label,
        &Expect {
            decision: case.decision,
            flow: "",
            selectors: &chrome_app,
            tamper_id: "",
            status: "BROWSER_STATUS_FALLBACK",
            log_seq: 0,
        },
    ));
    want_headline(misses, case.label, hit.as_ref(), case.headline);
}

fn edge_case(misses: &mut Vec<String>, catalog: &Catalog) {
    let mut edge = open_probe(catalog);
    let edge_missing = selectors(EDGE, "", true);
    edge.configure(NetworkMode::DnsOnly, false, false);
    let edge_off = edge.on_install(&app(EDGE, AT, ""));
    let edge_off_tamper = tamper_id(EDGE, AT);
    misses.extend(expect(
        edge_off.as_ref(),
        "edge, setting off",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &edge_missing,
            tamper_id: &edge_off_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 1,
        },
    ));
    edge.configure(NetworkMode::DnsOnly, true, false);
    let edge_on = edge.on_install(&app(EDGE, AT + 100, ""));
    let edge_on_tamper = tamper_id(EDGE, AT + 100);
    misses.extend(expect(
        edge_on.as_ref(),
        "edge, setting on, dns-only",
        &Expect {
            decision: Decision::Block,
            flow: "browser-extension",
            selectors: &edge_missing,
            tamper_id: &edge_on_tamper,
            status: "BROWSER_STATUS_INSTALL_PENDING",
            log_seq: 2,
        },
    ));
}

fn want_headline(misses: &mut Vec<String>, label: &str, hit: Option<&Hit>, headline: &str) {
    let got = hit.map_or("", |row| row.headline.as_str());
    if got != headline {
        misses.push(format!("{label}: headline {got}, expected {headline}"));
    }
}

fn app<'a>(app_id: &'a str, at: i64, host: &'a str) -> InstalledApp<'a> {
    InstalledApp {
        app_id,
        at,
        browser_like: false,
        host,
    }
}

fn selectors(app_id: &str, host: &str, missing: bool) -> Vec<String> {
    let mut keys = vec![format!("{APPS}/app/{app_id}")];
    if !host.is_empty() {
        keys.push(format!("{WEB}/host/{host}"));
    }
    if missing {
        keys.push(format!("{APPS}/browser_extension/missing"));
    }
    keys
}

fn tamper_id(app_id: &str, at: i64) -> String {
    format!("browser-extension-missing:{app_id}:{at}")
}
