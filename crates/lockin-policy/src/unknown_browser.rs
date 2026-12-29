//! Whether an app that is not in the browser catalog is acting as a browser.
//!
//! A bundled engine is enough. So is holding the browser role or answering ordinary
//! web links. A web view, a matching address bar, and DNS names are not. Private
//! addresses and a single label do not.

use std::net::IpAddr;

/// Old screen threshold. A web view no longer classifies an app as a browser.
pub const SCREEN_SITES: usize = 3;

/// Old traffic threshold after a web view. DNS names no longer classify an app.
pub const TRAFFIC_SITES: usize = 8;

/// Old traffic threshold with no web view. DNS names no longer classify an app.
pub const TRAFFIC_ALONE: usize = 32;

const MULTI: &[&str] = &[
    "co.uk",
    "org.uk",
    "ac.uk",
    "com.au",
    "net.au",
    "org.au",
    "co.jp",
    "com.br",
    "co.nz",
    "co.za",
    "com.mx",
    "com.tr",
    "com.ar",
    "co.in",
    "com.sg",
    "co.kr",
    "com.hk",
    "co.id",
    "com.tw",
    "com.my",
    "com.ph",
    "com.vn",
    "co.il",
    "com.ua",
    "github.io",
];

/// Why an unknown package was classified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserClass {
    Engine,
    Links,
    Screen,
    Traffic,
}

/// Whether the package is already in the browser catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogHit {
    Known,
    Unknown,
}

/// Facts already gathered.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug)]
pub struct BrowserSignals {
    pub catalog: CatalogHit,
    pub engine: bool,
    pub links: bool,
    pub web_sites: usize,
    pub address_match: bool,
    pub traffic_sites: usize,
    /// A web view was on screen even when its URL text was hidden.
    pub web_view_seen: bool,
}

/// Registrable site, or nothing for an address, a single label, or a bare suffix.
#[must_use]
pub fn registrable_domain(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    let labels: Vec<&str> = host.split('.').filter(|label| !label.is_empty()).collect();
    if labels.len() < 2
        || labels.iter().any(|label| !label_ok(label))
        || MULTI.contains(&host.as_str())
    {
        return None;
    }
    let extra = MULTI.iter().copied().find(|suffix| {
        host.len() > suffix.len()
            && host.as_bytes().get(host.len() - suffix.len() - 1) == Some(&b'.')
            && host.ends_with(suffix)
    });
    let take = extra.map_or(2, |suffix| suffix.split('.').count() + 1);
    if labels.len() < take {
        return None;
    }
    Some(labels[labels.len() - take..].join("."))
}

fn label_ok(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
}

/// Registrable domain, or a public IP. Loopback and private addresses are ignored.
///
/// A tab, comma, or newline in the name is ignored so it cannot rewrite the watch file.
#[must_use]
pub fn host_site(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let host = host
        .strip_prefix("https://")
        .or_else(|| host.strip_prefix("http://"))
        .unwrap_or(&host);
    let host = host.split(['/', '?', '#']).next().unwrap_or(host);
    let host = host.split('@').next_back().unwrap_or(host);
    let host = if let Some(literal) = host.strip_prefix('[') {
        literal.split(']').next().unwrap_or(literal)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    let host = host.trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_public_ip(ip).then_some(host.to_owned());
    }
    registrable_domain(host)
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_broadcast()
                && !ip.is_unspecified()
                && !ip.is_multicast()
        }
        IpAddr::V6(ip) => {
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_unicast_link_local()
                && !ip.is_unique_local()
                && !ip.is_multicast()
        }
    }
}

/// How many distinct registrable sites `hosts` names.
#[must_use]
pub fn count_sites<'a>(hosts: impl IntoIterator<Item = &'a str>) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for host in hosts {
        if let Some(domain) = registrable_domain(host) {
            seen.insert(domain);
        }
    }
    seen.len()
}

/// True when a bar host and a web view host are the same site.
#[must_use]
pub fn address_matches(web_hosts: &[String], bar_hosts: &[String]) -> bool {
    for bar in bar_hosts {
        if web_hosts.iter().any(|web| web.eq_ignore_ascii_case(bar)) {
            return true;
        }
        let Some(bar_site) = registrable_domain(bar) else {
            continue;
        };
        if web_hosts
            .iter()
            .any(|web| registrable_domain(web).as_ref() == Some(&bar_site))
        {
            return true;
        }
    }
    false
}

/// `None` when this package is a known browser, or the facts are not enough.
#[must_use]
pub fn classify_browser(signals: BrowserSignals) -> Option<BrowserClass> {
    if signals.catalog == CatalogHit::Known {
        return None;
    }
    if signals.engine {
        return Some(BrowserClass::Engine);
    }
    if signals.links {
        return Some(BrowserClass::Links);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals(patch: impl FnOnce(&mut BrowserSignals)) -> BrowserSignals {
        let mut signals = BrowserSignals {
            catalog: CatalogHit::Unknown,
            engine: false,
            links: false,
            web_sites: 0,
            address_match: false,
            traffic_sites: 0,
            web_view_seen: false,
        };
        patch(&mut signals);
        signals
    }

    #[test]
    fn registrable_sites_collapse_a_suffix_and_ignore_addresses() {
        assert_eq!(
            registrable_domain("WWW.Example.COM."),
            Some("example.com".into())
        );
        assert_eq!(
            registrable_domain("a.example.co.uk"),
            Some("example.co.uk".into())
        );
        assert_eq!(
            registrable_domain("a.example.co.in"),
            Some("example.co.in".into())
        );
        assert_eq!(
            registrable_domain("user.github.io"),
            Some("user.github.io".into())
        );
        assert_eq!(registrable_domain("co.uk"), None);
        assert_eq!(registrable_domain("1.1.1.1"), None);
        assert_eq!(registrable_domain("localhost"), None);
        assert_eq!(registrable_domain("a.test\t.evil"), None);
        assert_eq!(host_site("https://b.test/x"), Some("b.test".into()));
        assert_eq!(host_site("1.1.1.1"), Some("1.1.1.1".into()));
        assert_eq!(host_site("127.0.0.1"), None);
        assert_eq!(host_site("10.0.0.8"), None);
        assert_eq!(count_sites(["www.a.test", "a.test", "b.test"]), 2);
    }

    #[test]
    fn an_engine_or_the_link_probes_are_enough_and_a_known_app_is_not() {
        assert_eq!(
            classify_browser(signals(|row| row.engine = true)),
            Some(BrowserClass::Engine)
        );
        assert_eq!(
            classify_browser(signals(|row| row.links = true)),
            Some(BrowserClass::Links)
        );
        assert_eq!(
            classify_browser(signals(|row| {
                row.catalog = CatalogHit::Known;
                row.engine = true;
            })),
            None
        );
    }

    #[test]
    fn a_web_view_an_address_bar_and_dns_names_do_not_classify() {
        assert_eq!(classify_browser(signals(|row| row.web_sites = 3)), None);
        assert_eq!(
            classify_browser(signals(|row| row.address_match = true)),
            None
        );
        assert_eq!(classify_browser(signals(|row| row.traffic_sites = 8)), None);
        assert_eq!(
            classify_browser(signals(|row| row.traffic_sites = TRAFFIC_ALONE)),
            None
        );
        assert_eq!(
            classify_browser(signals(|row| {
                row.web_view_seen = true;
                row.traffic_sites = 8;
            })),
            None
        );
        assert_eq!(
            classify_browser(signals(|row| {
                row.web_sites = 1;
                row.traffic_sites = 8;
            })),
            None
        );
        assert!(address_matches(
            &["www.example.com".into()],
            &["example.com".into()]
        ));
    }
}
