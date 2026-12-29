//! Hosts-file and FMHY markdown parsers, plus the community-host skip list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) const MAX_BODY: u64 = 32 * 1024 * 1024;

const SKIP: &[&str] = &[
    "reddit.com",
    "discord.com",
    "discord.gg",
    "discordapp.com",
    "discordapp.net",
    "t.me",
    "telegram.me",
    "telegram.org",
    "telegram.dog",
    "github.com",
    "gitlab.com",
    "codeberg.org",
    "wikipedia.org",
    "x.com",
    "twitter.com",
];

/// Hosts that site-list parsers never index (community links on FMHY pages, etc.).
/// Also applied at runtime against already-cached `.idx` files so stale indexes cannot
/// sinkhole collateral domains like `gateway.discord.gg`.
pub(crate) const fn skipped_hosts() -> &'static [&'static str] {
    SKIP
}

pub(super) fn read_hosts(path: &Path) -> Result<Vec<String>, &'static str> {
    let bytes = read_body(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "bad_body")?;
    let hosts = parse_hosts(text);
    if hosts.is_empty() {
        Err("empty")
    } else {
        Ok(hosts)
    }
}

pub(super) fn read_collection_hosts(
    path: &Path,
    headings: &[&str],
) -> Result<Vec<String>, &'static str> {
    let parsed = read_fmhy(path)?;
    let mut hosts = BTreeSet::new();
    for heading in headings {
        if let Some((_title, heading_hosts)) = parsed.get(*heading) {
            hosts.extend(heading_hosts.iter().cloned());
        }
    }
    if hosts.is_empty() {
        Err("empty")
    } else {
        Ok(hosts.into_iter().collect())
    }
}

pub(super) fn read_fmhy(
    path: &Path,
) -> Result<BTreeMap<String, (String, Vec<String>)>, &'static str> {
    let bytes = read_body(path)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "bad_body")?;
    let parsed = parse_fmhy(text);
    if parsed.is_empty() {
        Err("empty")
    } else {
        Ok(parsed)
    }
}

fn read_body(path: &Path) -> Result<Vec<u8>, &'static str> {
    let meta = std::fs::metadata(path).map_err(|_| "missing_body")?;
    if meta.len() > MAX_BODY {
        return Err("too_large");
    }
    let bytes = std::fs::read(path).map_err(|_| "missing_body")?;
    if bytes.len() as u64 > MAX_BODY {
        return Err("too_large");
    }
    Ok(bytes)
}

pub(super) fn parse_hosts(body: &str) -> Vec<String> {
    let mut hosts = BTreeSet::new();
    for raw in body.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.contains("||") || line.contains("##") || line.contains("@@") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        let name = if first == "0.0.0.0" || first == "127.0.0.1" {
            parts.next().unwrap_or("")
        } else {
            first
        };
        let Some(host) = lockin_netcore::canonical_host(name) else {
            continue;
        };
        if !skipped(&host) {
            hosts.insert(host);
        }
    }
    hosts.into_iter().collect()
}

pub(super) fn parse_fmhy(markdown: &str) -> BTreeMap<String, (String, Vec<String>)> {
    let mut parsed: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    let mut current: Option<(String, String)> = None;
    for line in markdown.lines() {
        if let Some(heading) = heading_line(line) {
            current = heading_of(heading);
            continue;
        }
        let Some((id, title)) = current.as_ref() else {
            continue;
        };
        for host in link_hosts(line) {
            parsed
                .entry(id.clone())
                .or_insert_with(|| (title.clone(), BTreeSet::new()))
                .1
                .insert(host);
        }
    }
    parsed
        .into_iter()
        .filter_map(|(id, (title, hosts))| {
            if hosts.is_empty() {
                None
            } else {
                Some((id, (title, hosts.into_iter().collect())))
            }
        })
        .collect()
}

/// The text after a level 1 or level 2 heading marker. A level 3 line stays in its parent.
fn heading_line(line: &str) -> Option<&str> {
    line.strip_prefix("## ").or_else(|| line.strip_prefix("# "))
}

fn heading_of(heading: &str) -> Option<(String, String)> {
    let title = heading
        .trim()
        .trim_start_matches(|ch: char| !ch.is_ascii_alphanumeric())
        .trim()
        .to_owned();
    let mut slug = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.len() > 64 {
        slug.truncate(64);
        while slug.ends_with('-') {
            slug.pop();
        }
    }
    if title.is_empty() || super::file_id(&slug).is_none() {
        return None;
    }
    Some((slug, title))
}

fn link_hosts(line: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    let bytes = line.as_bytes();
    let mut index = 0usize;
    while index + 10 < bytes.len() {
        let is_link = bytes[index] == b']'
            && bytes.get(index + 1) == Some(&b'(')
            && line[index + 2..].starts_with("https://");
        if !is_link {
            index += 1;
            continue;
        }
        let start = index + 2;
        let rest = &line[start..];
        let end = rest.find([')', ' ', '\n']).unwrap_or(rest.len());
        if let Some(host) = url_host(&rest[..end])
            && !skipped(&host)
        {
            hosts.push(host);
        }
        index = start + end;
    }
    hosts
}

pub(super) fn url_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].split(':').next().unwrap_or("");
    lockin_netcore::canonical_host(host)
}

pub(crate) fn skipped(host: &str) -> bool {
    SKIP.iter().any(|name| {
        host == *name
            || host
                .strip_suffix(name)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}
