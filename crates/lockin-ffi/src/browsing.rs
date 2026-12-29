//! Buddy-visible browsing, search query extraction, and DNS query outbox records.

use std::path::Path;

use lockin_proto::activity::v1::{BrowsingEntryKind, BrowsingRecord};
use lockin_proto::sync::v1::outbox_record::Body;
use prost::Message;

use crate::CoreError;
use crate::runtime::{
    append_buddy_outbox_record, commit_runtime, lock_runtime, note_runtime_dir, read_store,
};

const DEDUP_WINDOW_MS: i64 = 15_000;

/// Extracts `(engine_name, decoded_query)` when `raw_url` is a recognized search engine URL.
#[must_use]
pub fn extract_search_query(raw_url: &str) -> Option<(String, String)> {
    let parsed = parse_url_parts(raw_url)?;
    let host = parsed.host.as_str();
    let path = parsed.path;
    let query = parsed.query;
    if query.is_empty() {
        return None;
    }

    let (engine, param_keys): (&str, &[&str]) =
        if is_google_host(host) && path_matches(path, "/search") {
            ("Google", &["q"])
        } else if is_domain(host, "duckduckgo.com") {
            ("DuckDuckGo", &["q"])
        } else if is_domain(host, "bing.com") && path_matches(path, "/search") {
            ("Bing", &["q"])
        } else if is_domain(host, "search.brave.com") {
            ("Brave", &["q"])
        } else if is_domain(host, "youtube.com") && path_matches(path, "/results") {
            ("YouTube", &["search_query"])
        } else if is_domain(host, "search.yahoo.com") {
            ("Yahoo", &["p"])
        } else if is_domain(host, "startpage.com") {
            ("Startpage", &["query", "q"])
        } else if is_domain(host, "ecosia.org") {
            ("Ecosia", &["q"])
        } else if is_domain(host, "kagi.com") {
            ("Kagi", &["q"])
        } else if is_domain(host, "reddit.com") && path_matches(path, "/search") {
            ("Reddit", &["q"])
        } else if is_domain(host, "qwant.com") {
            ("Qwant", &["q"])
        } else {
            return None;
        };

    for key in param_keys {
        if let Some(value) = query_param(query, key) {
            let decoded = percent_decode(value);
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                return Some((engine.to_owned(), trimmed.to_owned()));
            }
        }
    }
    None
}

/// Enqueues a buddy-visible browsing or DNS entry in the durable outbox.
///
/// Deduplicates against the most recent `BuddyBrowsing` record in the outbox if `(app_id, url,
/// host)` matches within 15,000 ms, returning `Ok(String::new())`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when the store cannot be read or
/// committed.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn enqueue_buddy_browsing(
    files_dir: String,
    app_id: String,
    url_or_host: String,
    entry_kind: i32,
    now_unix_ms: i64,
) -> Result<String, CoreError> {
    note_runtime_dir(&files_dir);
    let trimmed = url_or_host.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    let Some(parts) = parse_url_parts(trimmed) else {
        return Ok(String::new());
    };
    let host = parts.host;
    if host.is_empty() {
        return Ok(String::new());
    }
    let url = if entry_kind == i32::from(BrowsingEntryKind::DnsQuery)
        && !trimmed.contains("://")
        && !trimmed.contains('/')
        && !trimmed.contains('?')
    {
        String::new()
    } else {
        trimmed.to_owned()
    };

    let (kind, search_query, search_engine) = if entry_kind
        == i32::from(BrowsingEntryKind::PageVisit)
        && let Some((engine, query)) = extract_search_query(trimmed)
    {
        (i32::from(BrowsingEntryKind::SearchQuery), query, engine)
    } else {
        (entry_kind, String::new(), String::new())
    };

    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let store = read_store(dir)?.unwrap_or_default();
    let mut runtime = store.runtime.clone().unwrap_or_default();

    let is_duplicate = runtime
        .outbox
        .iter()
        .rev()
        .find_map(|record| match record.body.as_ref() {
            Some(Body::BuddyBrowsing(bytes)) => BrowsingRecord::decode(bytes.as_slice()).ok(),
            _ => None,
        })
        .is_some_and(|last| {
            last.app_id == app_id
                && last.url == url
                && last.host == host
                && now_unix_ms >= last.at_unix_ms
                && now_unix_ms.saturating_sub(last.at_unix_ms) <= DEDUP_WINDOW_MS
        });
    if is_duplicate {
        return Ok(String::new());
    }

    let id = append_buddy_outbox_record(&mut runtime, now_unix_ms, |id| {
        let record = BrowsingRecord {
            id: id.to_owned(),
            at_unix_ms: now_unix_ms,
            kind,
            app_id,
            url,
            host,
            search_query,
            search_engine,
        };
        Body::BuddyBrowsing(record.encode_to_vec())
    })?;
    commit_runtime(dir, store, runtime)?;
    Ok(id)
}

struct UrlParts<'a> {
    host: String,
    path: &'a str,
    query: &'a str,
}

fn parse_url_parts(raw: &str) -> Option<UrlParts<'_>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let after_scheme = if let Some(idx) = without_fragment.find("://") {
        let scheme = &without_fragment[..idx];
        if !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
        {
            &without_fragment[idx + 3..]
        } else {
            without_fragment
        }
    } else {
        without_fragment
    };

    let (authority_and_path, query) = match after_scheme.split_once('?') {
        Some((before, q)) => (before, q),
        None => (after_scheme, ""),
    };
    let (authority, path) = match authority_and_path.find('/') {
        Some(idx) => (&authority_and_path[..idx], &authority_and_path[idx..]),
        None => (authority_and_path, "/"),
    };
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let raw_host = if host_port.starts_with('[') {
        host_port
            .strip_prefix('[')
            .and_then(|rest| rest.split(']').next())
            .unwrap_or(host_port)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    let host = raw_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(UrlParts { host, path, query })
}

fn is_domain(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn is_google_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    if labels[0] == "google" {
        return labels[1..].iter().all(|part| !part.is_empty());
    }
    labels.len() >= 3
        && matches!(labels[0], "www" | "m" | "encrypted")
        && labels[1] == "google"
        && labels[2..].iter().all(|part| !part.is_empty())
}

fn path_matches(path: &str, expected: &str) -> bool {
    path == expected || path.starts_with(&format!("{expected}/"))
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == key {
            return Some(v);
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::sync::v1::OutboxRecord;

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "lockin-browsing-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn extracts_search_queries_across_all_supported_engines() {
        let cases = [
            (
                "https://www.google.com/search?q=rust+async%20streams&hl=en",
                Some(("Google", "rust async streams")),
            ),
            (
                "https://google.co.uk/search?client=firefox&q=hello%26world",
                Some(("Google", "hello&world")),
            ),
            ("https://google.com/maps?q=pizza", None),
            (
                "https://duckduckgo.com/?q=privacy+tools",
                Some(("DuckDuckGo", "privacy tools")),
            ),
            (
                "https://www.bing.com/search?q=bing+test",
                Some(("Bing", "bing test")),
            ),
            (
                "https://search.brave.com/search?q=brave+browser",
                Some(("Brave", "brave browser")),
            ),
            (
                "https://www.youtube.com/results?search_query=lofi+beats",
                Some(("YouTube", "lofi beats")),
            ),
            (
                "https://search.yahoo.com/search?p=yahoo+query",
                Some(("Yahoo", "yahoo query")),
            ),
            (
                "https://www.startpage.com/sp/search?query=start+one",
                Some(("Startpage", "start one")),
            ),
            (
                "https://www.startpage.com/do/search?q=start+two",
                Some(("Startpage", "start two")),
            ),
            (
                "https://www.ecosia.org/search?q=plant+trees",
                Some(("Ecosia", "plant trees")),
            ),
            (
                "https://kagi.com/search?q=kagi+search",
                Some(("Kagi", "kagi search")),
            ),
            (
                "https://www.reddit.com/search/?q=selfhosted",
                Some(("Reddit", "selfhosted")),
            ),
            (
                "https://www.qwant.com/?q=european+search",
                Some(("Qwant", "european search")),
            ),
            ("https://www.google.com/search?q=+", None),
            ("https://example.com/?q=not+a+search", None),
        ];

        for (url, expected) in cases {
            assert_eq!(
                extract_search_query(url),
                expected.map(|(e, q)| (e.to_owned(), q.to_owned())),
                "url={url}"
            );
        }
    }

    #[test]
    fn browsing_outbox_dedups_and_dispatches_per_partner() {
        let path = dir("outbox");
        let id1 = enqueue_buddy_browsing(
            path.clone(),
            "com.android.chrome".to_owned(),
            "https://www.google.com/search?q=rust+lang".to_owned(),
            i32::from(BrowsingEntryKind::PageVisit),
            10_000,
        )
        .unwrap();
        assert_eq!(id1, "o-00000000000000000001");

        // Same (app_id, url, host) within 15,000 ms is deduplicated.
        let dup = enqueue_buddy_browsing(
            path.clone(),
            "com.android.chrome".to_owned(),
            "https://www.google.com/search?q=rust+lang".to_owned(),
            i32::from(BrowsingEntryKind::PageVisit),
            25_000,
        )
        .unwrap();
        assert_eq!(dup.len(), 0);

        // Beyond 15,000 ms is enqueued.
        let id2 = enqueue_buddy_browsing(
            path.clone(),
            "com.android.chrome".to_owned(),
            "https://www.google.com/search?q=rust+lang".to_owned(),
            i32::from(BrowsingEntryKind::PageVisit),
            25_001,
        )
        .unwrap();
        assert_eq!(id2, "o-00000000000000000002");

        // DNS query keeps DNS_QUERY kind and extracts host.
        let id3 = enqueue_buddy_browsing(
            path.clone(),
            "com.example.app".to_owned(),
            "Example.COM.".to_owned(),
            i32::from(BrowsingEntryKind::DnsQuery),
            26_000,
        )
        .unwrap();
        assert_eq!(id3, "o-00000000000000000003");

        let pending =
            crate::runtime::read_buddy_outbox(path.clone(), "partner-a".to_owned(), 10).unwrap();
        assert_eq!(pending.len(), 3);
        let first_rec = OutboxRecord::decode(pending[0].as_slice()).unwrap();
        let Some(Body::BuddyBrowsing(browsing_bytes)) = first_rec.body else {
            panic!("expected BuddyBrowsing");
        };
        let browsing = BrowsingRecord::decode(browsing_bytes.as_slice()).unwrap();
        assert_eq!(browsing.kind(), BrowsingEntryKind::SearchQuery);
        assert_eq!(browsing.search_engine, "Google");
        assert_eq!(browsing.search_query, "rust lang");
        assert_eq!(browsing.host, "www.google.com");

        let dns_rec = OutboxRecord::decode(pending[2].as_slice()).unwrap();
        let Some(Body::BuddyBrowsing(dns_bytes)) = dns_rec.body else {
            panic!("expected BuddyBrowsing");
        };
        let dns = BrowsingRecord::decode(dns_bytes.as_slice()).unwrap();
        assert_eq!(dns.kind(), BrowsingEntryKind::DnsQuery);
        assert_eq!(dns.host, "example.com");
        assert_eq!(dns.url.len(), 0);

        assert!(
            crate::runtime::mark_buddy_outbox_dispatched(path.clone(), id1, "partner-a".to_owned())
                .unwrap()
        );
        assert_eq!(
            crate::runtime::read_buddy_outbox(path.clone(), "partner-a".to_owned(), 10)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            crate::runtime::read_buddy_outbox(path.clone(), "partner-b".to_owned(), 10)
                .unwrap()
                .len(),
            3
        );
        let _ = std::fs::remove_dir_all(&path);
    }
}
