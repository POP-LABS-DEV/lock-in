//! On-device host indexes for site lists and FMHY. The bytes stay in `site-lists/`.

#[cfg(test)]
use std::cell::RefCell;
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::sync::Mutex;

use lockin_proto::builtin::v1::WebConfig;
use lockin_proto::extension::v1::{ExtensionPack, SelectorRef};
#[cfg(test)]
use lockin_proto::policy::v1::EvalContext;
use lockin_proto::policy::v1::Flow;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::CoreError;
#[cfg(test)]
use crate::bundle_edit::load_bundle;
use crate::list_source::{self, URL_BARS};

#[path = "lists_index.rs"]
mod index;
#[path = "lists_nsfw.rs"]
mod nsfw;
#[path = "lists_parse.rs"]
mod parse;
#[path = "lists_store.rs"]
mod store;

pub use nsfw::is_suspected_nsfw_host;

pub(crate) use index::{
    blocking_named_indexes, browser_page_list_refs, browser_page_lists_ready, mapped_list_ids,
    webview_list_refs,
};
pub(crate) use parse::{skipped, skipped_hosts};
pub(crate) use store::{delete_list_files, retain_indexes};

#[cfg(test)]
use index::blocking_indexes;
#[cfg(test)]
use parse::{MAX_BODY, parse_fmhy, parse_hosts};

pub(super) const LIST_DIR: &str = "site-lists";
pub(super) const LIST_KIND: &str = "list";
const HOST_KIND: &str = "host";
const WALK: &str = "walk";
/// Samsung Internet wraps address-bar text in bidi controls.
const BIDI_MARKS: &[char] = &[
    '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}',
    '\u{2067}', '\u{2068}', '\u{2069}',
];

#[cfg(not(test))]
static SITE_DIR: Mutex<Option<String>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    static TEST_DIR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Remembers where `site-lists/` lives for the VPN session and window events.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn note_site_list_dir(dir: String) {
    #[cfg(test)]
    {
        TEST_DIR.with(|cell| *cell.borrow_mut() = Some(dir));
    }
    #[cfg(not(test))]
    {
        *SITE_DIR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(dir);
    }
}

/// Indexes `site-lists/<id>.body.tmp` for one blocklist extension.
///
/// A non-empty `error` leaves the previous index. The body file is deleted either way.
/// Host bytes are not written into the bundle. The id is the list slug, such as `ads`.
///
/// # Errors
///
/// [`CoreError::Store`] when the id is not a published list.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_blocklist(
    files_dir: String,
    id: String,
    error: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let _ = now_unix_ms;
    let dir = Path::new(&files_dir);
    note_site_list_dir(files_dir.clone());
    if !is_blocklist(&id) {
        return Err(store("bad_id"));
    }
    let Some(safe) = file_id(&id) else {
        return Err(store("bad_id"));
    };
    let body = list_path(dir, &format!("{safe}.body.tmp"));
    if !error.is_empty() {
        let _ = std::fs::remove_file(&body);
        store::write_err(dir, safe, &error);
        return store::bundle_bytes(dir);
    }
    let outcome = if let Some((_, _page, headings)) = list_source::SITE_COLLECTIONS
        .iter()
        .find(|(slug, _, _)| *slug == id)
    {
        parse::read_collection_hosts(&body, headings).map(|hosts| {
            let mut merged: std::collections::BTreeSet<String> = hosts.into_iter().collect();
            for extra in list_source::collection_extra_hosts(&id) {
                merged.insert((*extra).to_owned());
            }
            merged.into_iter().collect()
        })
    } else {
        parse::read_hosts(&body)
    };
    let _ = std::fs::remove_file(&body);
    match outcome {
        Ok(hosts) => store::finish_list(dir, safe, &hosts),
        Err(reason) => {
            store::write_err(dir, safe, reason);
            store::bundle_bytes(dir)
        }
    }
}

/// Indexes one FMHY page body into one file per heading and refreshes the union file.
///
/// The body is `site-lists/fmhy-<page>.body.tmp`, where `<page>` is one of
/// [`list_source::FMHY_PAGES`]. Each heading is `site-lists/fmhy-<page>-<heading>.idx`, so a
/// heading on one page never collides with the same name on the other. The union
/// `site-lists/fmhy.idx` is every heading index on disk, which keeps it the same however many
/// pages have synced. A rule on `lock-in.extension.list.media` reads the union. A rule on
/// `lock-in.extension.list.media.<page>.<heading>` reads that heading's file.
///
/// A non-empty `error` leaves the previous index. The body is deleted either way.
///
/// # Errors
///
/// [`CoreError::Store`] when the page is not an FMHY page or the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_fmhy(
    files_dir: String,
    page: String,
    error: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let _ = now_unix_ms;
    let dir = Path::new(&files_dir);
    note_site_list_dir(files_dir.clone());
    if list_source::fmhy_page_url(&page).is_none() {
        return Err(store("bad_page"));
    }
    let body = list_path(dir, &format!("fmhy-{page}.body.tmp"));
    if !error.is_empty() {
        let _ = std::fs::remove_file(&body);
        store::write_err(dir, "fmhy", &error);
        return store::bundle_bytes(dir);
    }
    let outcome = parse::read_fmhy(&body);
    let _ = std::fs::remove_file(&body);
    match outcome {
        Ok(parsed) => store::finish_fmhy(dir, &page, &parsed),
        Err(reason) => {
            store::write_err(dir, "fmhy", reason);
            store::bundle_bytes(dir)
        }
    }
}

/// One FMHY heading from the last successful sync, so a rule can pick it.
#[derive(uniffi::Record)]
pub struct MediaHeading {
    /// The selector key for this heading: `media.<page>.<heading>`.
    pub id: String,
    pub page: String,
    pub title: String,
}

/// Every FMHY heading from the last successful sync, video page first.
///
/// Empty before the first sync. The union `lock-in.extension.list.media` is "All of FMHY" and
/// is not a heading.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn media_headings(files_dir: String) -> Vec<MediaHeading> {
    let dir = Path::new(&files_dir);
    let mut out = Vec::new();
    for (page, _) in list_source::FMHY_PAGES {
        for (heading, title) in store::read_heads(dir, page) {
            out.push(MediaHeading {
                id: format!("{}.{}.{}", list_source::MEDIA_SLUG, page, heading),
                page: (*page).to_owned(),
                title,
            });
        }
    }
    out
}

fn is_blocklist(id: &str) -> bool {
    id != list_source::MEDIA_SLUG
        && (list_source::BLOCKLISTS.iter().any(|(slug, _)| *slug == id)
            || list_source::SITE_COLLECTIONS
                .iter()
                .any(|(slug, _, _)| *slug == id))
}

/// One node the accessibility walk can read a URL from.
#[derive(Clone, Copy)]
pub(crate) struct WindowHost<'a> {
    pub class_name: &'a str,
    pub text: &'a str,
    pub content_desc: &'a str,
    pub view_id: &'a str,
}

pub(super) fn page_hosts(bundle: &PolicyBundle, nodes: &[WindowHost<'_>]) -> Vec<String> {
    let mut hosts = Vec::new();
    if web_reads(bundle) {
        hosts.extend(webview_hosts(nodes));
    }
    for node in nodes {
        if !bar_hit(bundle, node.view_id) {
            continue;
        }
        remember(&mut hosts, node.text);
        remember(&mut hosts, node.content_desc);
    }
    hosts
}

fn bar_hit(bundle: &PolicyBundle, view_id: &str) -> bool {
    URL_BARS.iter().any(|(extension_id, needles)| {
        walk_on(bundle, extension_id)
            && needles
                .iter()
                .any(|needle| list_source::view_matches(view_id, needle))
    })
}

fn walk_on(bundle: &PolicyBundle, extension_id: &str) -> bool {
    bundle.extensions.iter().any(|row| {
        if !row.enabled {
            return false;
        }
        let Some(manifest) = row.manifest.as_ref() else {
            return false;
        };
        if manifest.id != extension_id {
            return false;
        }
        ExtensionPack::decode(row.config.as_slice())
            .is_ok_and(|pack| pack.choices.iter().any(|choice| choice.key == WALK))
    })
}

fn web_reads(bundle: &PolicyBundle) -> bool {
    web_config(bundle).is_some_and(|config| config.read_webview_urls)
}

pub(crate) fn has_path_scope(selector: &SelectorRef) -> bool {
    selector.key.contains('/')
        || selector.params.get("path").is_some_and(|p| !p.is_empty())
        || selector
            .params
            .get("allow_paths")
            .is_some_and(|p| !p.is_empty())
}

fn is_host_exception(selector: &SelectorRef) -> bool {
    selector.kind == HOST_KIND && !selector.key.is_empty()
}

pub(super) fn is_host_exempted(flow: &Flow, host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    if host.is_empty() {
        return false;
    }
    flow.exceptions.iter().any(|except| {
        is_host_exception(except)
            && !has_path_scope(except)
            && host_pattern_matches(&except.key, host)
    })
}

pub(crate) fn host_pattern_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim().trim_end_matches('.');
    if pattern.is_empty() {
        return false;
    }
    if let Some(rest) = pattern.strip_prefix("*.")
        && !rest.contains(['*', '?'])
    {
        return !rest.is_empty() && is_same_or_subdomain(host, rest);
    }
    if pattern.contains(['*', '?']) {
        return wildcard_host_matches(pattern, host);
    }
    is_same_or_subdomain(host, pattern)
}

fn is_same_or_subdomain(domain: &str, parent: &str) -> bool {
    domain.eq_ignore_ascii_case(parent)
        || domain
            .len()
            .checked_sub(parent.len() + 1)
            .is_some_and(|dot| {
                domain.as_bytes()[dot] == b'.'
                    && domain
                        .get(dot + 1..)
                        .is_some_and(|tail| tail.eq_ignore_ascii_case(parent))
            })
}

fn wildcard_host_matches(pattern: &str, host: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let h: Vec<u8> = host.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let (mut pi, mut hi) = (0usize, 0usize);
    let (mut star_pi, mut star_hi) = (None::<usize>, 0usize);
    while hi < h.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == h[hi]) {
            pi += 1;
            hi += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            star_hi = hi;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_hi += 1;
            hi = star_hi;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

pub(super) fn skip_for(flow: &Flow) -> Vec<String> {
    flow.exceptions
        .iter()
        .filter(|exception| is_host_exception(exception) && !has_path_scope(exception))
        .filter_map(|exception| {
            let key = exception.key.trim().trim_end_matches('.');
            if let Some(rest) = key.strip_prefix("*.") {
                (!rest.is_empty() && !rest.contains(['*', '?'])).then(|| rest.to_owned())
            } else {
                (!key.contains(['*', '?'])).then(|| key.to_owned())
            }
        })
        .collect()
}

fn webview_hosts(nodes: &[WindowHost<'_>]) -> Vec<String> {
    let mut hosts = Vec::new();
    for node in nodes {
        if !node.class_name.contains("WebView") && !node.class_name.contains("GeckoView") {
            continue;
        }
        remember(&mut hosts, node.text);
        remember(&mut hosts, node.content_desc);
    }
    hosts
}

fn remember(hosts: &mut Vec<String>, text: &str) {
    let trimmed_text = text.trim().trim_matches(BIDI_MARKS);
    if !trimmed_text.contains(char::is_whitespace)
        && let Some(host) =
            parse::url_host(trimmed_text).or_else(|| lockin_netcore::canonical_host(trimmed_text))
        && host.contains('.')
        && !hosts.contains(&host)
    {
        hosts.push(host);
        return;
    }
    for word in trimmed_text.split_whitespace() {
        let trimmed = word
            .trim_matches(BIDI_MARKS)
            .trim_matches(['.', ',', ';', ':', '/', '?', '#', '(', ')']);
        if let Some(host) =
            parse::url_host(trimmed).or_else(|| lockin_netcore::canonical_host(trimmed))
            && host.contains('.')
            && !hosts.contains(&host)
        {
            hosts.push(host);
        }
    }
}

fn web_config(bundle: &PolicyBundle) -> Option<WebConfig> {
    bundle.web.clone()
}

pub(crate) fn noted_dir() -> Option<PathBuf> {
    #[cfg(test)]
    let found = TEST_DIR.with(|cell| cell.borrow().clone().map(PathBuf::from));
    #[cfg(not(test))]
    let found = SITE_DIR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(PathBuf::from);
    found
}

pub(crate) fn list_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(LIST_DIR).join(name)
}

pub(crate) fn file_id(id: &str) -> Option<&str> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return None;
    }
    Some(id)
}

pub(super) fn store(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod tests;
