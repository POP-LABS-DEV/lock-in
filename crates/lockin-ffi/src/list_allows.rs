//! Hosts a site list still allows.
//!
//! They live on `BlocklistSubscription.allowed_hosts` and apply to every rule
//! that selects that list. A domain covers its subdomains.

use lockin_proto::builtin::v1::{BlocklistSubscription, WebConfig};
use lockin_proto::sync::v1::PolicyBundle;

use crate::lists::host_pattern_matches;

/// `www.thp.ca` and a pasted URL become `thp.ca`. `*.example.com` stays.
pub(crate) fn normalize_list_host(raw: &str) -> Option<String> {
    let mut text = raw.trim().to_ascii_lowercase();
    if text.is_empty() {
        return None;
    }
    if let Some(idx) = text.find("://") {
        text = text[idx + 3..].to_owned();
    }
    if let Some(idx) = text.find(['/', '?', '#']) {
        text = text[..idx].to_owned();
    }
    if let Some(idx) = text.rfind('@') {
        text = text[idx + 1..].to_owned();
    }
    text = text.trim().to_owned();
    if text.starts_with('[') {
        let end = text.find(']').filter(|end| *end > 1)?;
        text = text[1..end].to_owned();
    } else if let Some(colon) = text.rfind(':')
        && colon > 0
        && text[colon + 1..].parse::<u16>().is_ok()
    {
        text = text[..colon].to_owned();
    }
    while text.starts_with("www.") {
        text = text[4..].to_owned();
    }
    text = text.trim_end_matches('.').to_owned();
    if text.is_empty() || text.contains(' ') || !text.contains('.') {
        return None;
    }
    if text.contains('*') && !text.starts_with("*.") {
        return None;
    }
    if text == "*." {
        return None;
    }
    Some(text)
}

pub(crate) fn normalize_web_list_allows(config: &mut WebConfig) {
    for list in &mut config.lists {
        let mut hosts = Vec::new();
        for host in list.allowed_hosts.drain(..) {
            if let Some(norm) = normalize_list_host(&host)
                && !hosts.iter().any(|kept: &String| kept == &norm)
            {
                hosts.push(norm);
            }
        }
        list.allowed_hosts = hosts;
    }
}

/// True when `host` is on this list's allow, including a subdomain.
pub(crate) fn list_allows_host(bundle: &PolicyBundle, slug: &str, host: &str) -> bool {
    bundle.web.as_ref().is_some_and(|web| {
        web.lists.iter().any(|list| {
            list.id == slug
                && list
                    .allowed_hosts
                    .iter()
                    .any(|pattern| host_pattern_matches(pattern, host))
        })
    })
}

/// DNS skip entries for one list. A `*.parent` pattern skips `parent`.
pub(crate) fn list_allow_skips(bundle: &PolicyBundle, slug: &str) -> Vec<String> {
    let Some(web) = bundle.web.as_ref() else {
        return Vec::new();
    };
    let Some(list) = web.lists.iter().find(|list| list.id == slug) else {
        return Vec::new();
    };
    list.allowed_hosts
        .iter()
        .filter_map(|pattern| {
            let key = pattern.trim().trim_end_matches('.');
            if let Some(rest) = key.strip_prefix("*.") {
                (!rest.is_empty() && !rest.contains(['*', '?'])).then(|| rest.to_owned())
            } else if !key.is_empty() && !key.contains(['*', '?']) {
                Some(key.to_owned())
            } else {
                None
            }
        })
        .collect()
}

/// Lists whose allow grew. Each list carries only the new hosts.
pub(crate) fn added_list_allows(current: &WebConfig, incoming: &WebConfig) -> WebConfig {
    let mut lists = Vec::new();
    for row in &incoming.lists {
        let id = row.id.trim();
        if id.is_empty() {
            continue;
        }
        let existing = current.lists.iter().find(|old| old.id == id);
        let added: Vec<String> = row
            .allowed_hosts
            .iter()
            .filter(|host| {
                !existing.is_some_and(|old| {
                    old.allowed_hosts
                        .iter()
                        .any(|item| item.eq_ignore_ascii_case(host))
                })
            })
            .cloned()
            .collect();
        if added.is_empty() {
            continue;
        }
        lists.push(BlocklistSubscription {
            id: id.to_owned(),
            title: row.title.clone(),
            allowed_hosts: added,
            ..BlocklistSubscription::default()
        });
    }
    WebConfig {
        lists,
        ..WebConfig::default()
    }
}

/// Incoming config with the new allows removed, so a tighten can write now.
pub(crate) fn without_added_allows(
    current: &WebConfig,
    incoming: &WebConfig,
    additions: &WebConfig,
) -> WebConfig {
    let mut written = incoming.clone();
    for added in &additions.lists {
        if let Some(row) = written.lists.iter_mut().find(|row| row.id == added.id) {
            row.allowed_hosts.retain(|host| {
                !added
                    .allowed_hosts
                    .iter()
                    .any(|extra| extra.eq_ignore_ascii_case(host))
            });
        }
    }
    written.lists.retain(|row| {
        let known = current.lists.iter().any(|old| old.id == row.id);
        known
            || !row.allowed_hosts.is_empty()
            || !row.url.is_empty()
            || row.host_count != 0
            || !row.description.is_empty()
    });
    written
}

pub(crate) fn merge_list_allows(web: &mut WebConfig, additions: &WebConfig) {
    for added in &additions.lists {
        if added.id.is_empty() {
            continue;
        }
        match web.lists.iter_mut().find(|row| row.id == added.id) {
            Some(row) => {
                if row.title.is_empty() && !added.title.is_empty() {
                    row.title.clone_from(&added.title);
                }
                for host in &added.allowed_hosts {
                    if !row
                        .allowed_hosts
                        .iter()
                        .any(|item| item.eq_ignore_ascii_case(host))
                    {
                        row.allowed_hosts.push(host.clone());
                    }
                }
            }
            None => web.lists.push(added.clone()),
        }
    }
}
