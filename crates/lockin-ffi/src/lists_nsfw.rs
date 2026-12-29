//! Local NSFW host gate used before any favicon lookup.

use std::path::Path;

/// True when `host` matches an on-device adult blocklist index (`site-lists/porn.idx`,
/// `nsfw.idx`, `adult.idx`) or conservative explicit-domain heuristics.
///
/// Used as a purely local gate before any website favicon lookup so NSFW domains are never
/// queried over any network.
#[uniffi::export]
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn is_suspected_nsfw_host(files_dir: String, host: String) -> bool {
    let Some(normalized) = normalize_host_for_nsfw_check(&host) else {
        return false;
    };
    if matches_nsfw_heuristic(&normalized) {
        return true;
    }
    let dir = Path::new(&files_dir);
    for slug in ["porn", "adult", "nsfw"] {
        if let Some(index) = super::index::map_slug(dir, slug)
            && host_or_parent_in_index(&index, &normalized)
        {
            return true;
        }
    }
    false
}

fn normalize_host_for_nsfw_check(raw: &str) -> Option<String> {
    let mut text = raw.trim().to_ascii_lowercase();
    if text.is_empty() {
        return None;
    }
    if let Some(pos) = text.find("://") {
        text = text[pos + 3..].to_owned();
    }
    for sep in ['/', '?', '#'] {
        if let Some(pos) = text.find(sep) {
            text.truncate(pos);
        }
    }
    if let Some(pos) = text.rfind('@') {
        text = text[pos + 1..].to_owned();
    }
    if let Some((host_part, port_part)) = text.rsplit_once(':')
        && port_part.chars().all(|c| c.is_ascii_digit())
    {
        text = host_part.to_owned();
    }
    while let Some(stripped) = text.strip_prefix("www.") {
        text = stripped.to_owned();
    }
    let trimmed = text.trim_end_matches('.');
    lockin_netcore::canonical_host(trimmed)
}

fn host_or_parent_in_index(index: &lockin_netcore::HostIndex, host: &str) -> bool {
    let mut current = host;
    loop {
        if index.contains(current) {
            return true;
        }
        let Some((_, rest)) = current.split_once('.') else {
            return false;
        };
        if !rest.contains('.') {
            return false;
        }
        current = rest;
    }
}

fn matches_nsfw_heuristic(host: &str) -> bool {
    const NSFW_TLDS: &[&str] = &[".xxx", ".porn", ".sex", ".adult", ".cams", ".sexy"];
    if NSFW_TLDS.iter().any(|tld| host.ends_with(tld)) {
        return true;
    }
    const EXPLICIT_SUBSTRINGS: &[&str] = &[
        "porn",
        "hentai",
        "xvideos",
        "xnxx",
        "xhamster",
        "redtube",
        "youporn",
        "chaturbate",
        "onlyfans",
        "rule34",
        "nhentai",
        "e621",
        "brazzers",
        "bangbros",
        "spankbang",
        "stripchat",
        "bongacams",
        "myfreecams",
        "cam4",
        "eporner",
        "tnaflix",
        "erome",
        "hanime",
        "gelbooru",
        "danbooru",
        "sankaku",
        "fakku",
        "nsfw",
        "fapello",
        "coomer",
        "kemono",
        "xbooru",
        "javhd",
        "missav",
        "motherless",
        "efukt",
        "sexvid",
        "nudist",
        "livejasmin",
        "camsoda",
        "fansly",
        "manyvids",
        "clips4sale",
    ];
    for label in host.split('.') {
        if label.is_empty() {
            continue;
        }
        if matches!(
            label,
            "xxx" | "sex" | "adult" | "boobs" | "nude" | "nudes" | "milf" | "cams" | "erotica"
        ) {
            return true;
        }
        if EXPLICIT_SUBSTRINGS
            .iter()
            .any(|needle| label.contains(needle))
        {
            return true;
        }
    }
    false
}
