//! Pure parsers for `libredirect/instances` and `benbusby/farside` alt-frontend registries.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use serde::Deserialize;

use crate::services::ServiceCatalog;

#[derive(Deserialize)]
struct LibredirectEntry {
    #[serde(default)]
    clearnet: Vec<String>,
}

#[derive(Deserialize)]
struct FarsideEntry {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    fallback: String,
    #[serde(default)]
    instances: Vec<String>,
}

/// Parses `libredirect/instances` `data.json` into `service_id -> sorted clearnet hostnames`.
///
/// Rejects `.onion`/`.i2p`/`.loki`, raw IPs, `localhost`, and canonical hosts of the service.
///
/// # Errors
/// Returns `serde_json::Error` if `json` is not valid `libredirect` JSON.
pub fn parse_libredirect_json(
    catalog: &ServiceCatalog,
    json: &str,
) -> Result<BTreeMap<String, Vec<String>>, serde_json::Error> {
    let raw: BTreeMap<String, LibredirectEntry> = serde_json::from_str(json)?;
    let mut by_service: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in &catalog.services {
        for key in &entry.libredirect_keys {
            if let Some(group) = raw.get(key) {
                let set = by_service.entry(entry.id.clone()).or_default();
                for url in &group.clearnet {
                    if let Some(host) = extract_clearnet_host(url)
                        && !is_canonical_service_host(catalog, &entry.id, &host)
                    {
                        set.insert(host);
                    }
                }
            }
        }
    }
    Ok(by_service
        .into_iter()
        .filter(|(_, hosts)| !hosts.is_empty())
        .map(|(id, hosts)| (id, hosts.into_iter().collect()))
        .collect())
}

/// Parses `benbusby/farside` `services-full.json` into `service_id -> sorted clearnet hostnames`.
///
/// # Errors
/// Returns `serde_json::Error` if `json` is not valid `farside` JSON.
pub fn parse_farside_json(
    catalog: &ServiceCatalog,
    json: &str,
) -> Result<BTreeMap<String, Vec<String>>, serde_json::Error> {
    let raw: Vec<FarsideEntry> = serde_json::from_str(json)?;
    let mut by_service: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for item in raw {
        let kind = item.kind.trim().to_ascii_lowercase();
        if kind.is_empty() {
            continue;
        }
        for entry in &catalog.services {
            if entry
                .farside_types
                .iter()
                .any(|t| t.eq_ignore_ascii_case(&kind))
            {
                let set = by_service.entry(entry.id.clone()).or_default();
                for url in item.instances.iter().chain(std::iter::once(&item.fallback)) {
                    if let Some(host) = extract_clearnet_host(url)
                        && !is_canonical_service_host(catalog, &entry.id, &host)
                    {
                        set.insert(host);
                    }
                }
            }
        }
    }
    Ok(by_service
        .into_iter()
        .filter(|(_, hosts)| !hosts.is_empty())
        .map(|(id, hosts)| (id, hosts.into_iter().collect()))
        .collect())
}

/// Normalizes a `https://` or `http://` URL (or bare hostname) to a lowercase DNS hostname.
///
/// Returns `None` for non-HTTP schemes, `.onion`/`.i2p`/`.loki`/`.local`, `localhost`, IPs, or
/// invalid DNS labels.
#[must_use]
pub fn extract_clearnet_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_scheme = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if trimmed.contains("://") {
        return None;
    } else {
        trimmed
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    if authority.starts_with('[') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.');
    normalize_public_dns_host(host)
}

/// Normalizes a candidate DNS hostname and rejects IPs, `localhost`, and special-use TLDs.
#[must_use]
pub fn normalize_public_dns_host(raw: &str) -> Option<String> {
    let lower = raw.trim().trim_matches('.').to_ascii_lowercase();
    if lower.is_empty() || lower.len() > 253 || !lower.contains('.') {
        return None;
    }
    let tld = lower.rsplit('.').next().unwrap_or("");
    if lower == "localhost" || matches!(tld, "localhost" | "local" | "onion" | "i2p" | "loki") {
        return None;
    }
    if lower.parse::<IpAddr>().is_ok() {
        return None;
    }
    if !lower.split('.').all(valid_dns_label) {
        return None;
    }
    Some(lower)
}

fn valid_dns_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_canonical_service_host(catalog: &ServiceCatalog, service_id: &str, host: &str) -> bool {
    catalog
        .find_by_web_or_media_host(host)
        .is_some_and(|entry| entry.id.eq_ignore_ascii_case(service_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_libredirect_and_filters_tor_ips_and_canonical_hosts() {
        let catalog = ServiceCatalog::global();
        let json = r#"{
            "invidious": {
                "clearnet": [
                    "https://inv.nadeko.net",
                    "https://invidious.nerdvpn.de/",
                    "https://youtube.com",
                    "https://127.0.0.1:8080",
                    "https://localhost/watch"
                ],
                "tor": ["http://examplexyz.onion"]
            },
            "redlib": {
                "clearnet": ["https://redlib.catsarch.com"]
            }
        }"#;
        let parsed = parse_libredirect_json(catalog, json).expect("parse");
        let yt = parsed.get("youtube").expect("youtube hosts");
        assert!(yt.contains(&"inv.nadeko.net".to_owned()));
        assert!(yt.contains(&"invidious.nerdvpn.de".to_owned()));
        assert!(!yt.iter().any(|h| h == "youtube.com"));
        assert!(!yt.iter().any(|h| h == "127.0.0.1"));
        assert!(!yt.iter().any(|h| h == "localhost"));
        assert_eq!(
            parsed.get("reddit").expect("reddit hosts"),
            &vec!["redlib.catsarch.com".to_owned()]
        );
    }

    #[test]
    fn parses_farside_instances_and_fallbacks() {
        let catalog = ServiceCatalog::global();
        let json = r#"[
            {
                "type": "libreddit",
                "fallback": "https://redlib.freedit.eu",
                "instances": ["https://redlib.catsarch.com"]
            },
            {
                "type": "piped",
                "fallback": "https://piped.video",
                "instances": ["https://piped.kavin.rocks", "http://192.168.1.5"]
            }
        ]"#;
        let parsed = parse_farside_json(catalog, json).expect("parse");
        let yt = parsed.get("youtube").expect("youtube");
        assert!(yt.contains(&"piped.video".to_owned()));
        assert!(yt.contains(&"piped.kavin.rocks".to_owned()));
        let reddit = parsed.get("reddit").expect("reddit");
        assert!(reddit.contains(&"redlib.freedit.eu".to_owned()));
        assert!(reddit.contains(&"redlib.catsarch.com".to_owned()));
    }
}
