//! Mapped site-list indexes, list selectors, and the ready check.

use std::collections::HashSet;
use std::path::Path;

use lockin_policy::CompiledBundle;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Flow, HitSource, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::list_source;

/// Mapped indexes for enabled blocking flows that select an installed list extension.
///
/// The same index is mapped once. A missing file, or a rule whose extension was removed,
/// contributes nothing.
#[must_use]
#[cfg(test)]
pub(crate) fn blocking_indexes(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
) -> Vec<(lockin_netcore::HostIndex, Vec<String>)> {
    blocking_named_indexes(bundle, ctx)
        .into_iter()
        .map(|(_, idx, skip)| (idx, skip))
        .collect()
}

pub(crate) fn blocking_named_indexes(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
) -> Vec<(String, lockin_netcore::HostIndex, Vec<String>)> {
    let Some(dir) = super::noted_dir() else {
        return Vec::new();
    };
    let compiled = CompiledBundle::compile(bundle.clone());
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for flow in &bundle.flows {
        // Unset block_at_dns means true; explicit false keeps lists off VPN DNS.
        if !flow_blocks(flow) || flow.block_at_dns == Some(false) {
            continue;
        }
        // Check if flow is active at this context using a synthetic list hit.
        let list_selectors: Vec<_> = flow
            .selects
            .iter()
            .filter(|s| {
                s.kind == super::LIST_KIND
                    && !s.key.is_empty()
                    && selected_slug(bundle, s).is_some()
            })
            .cloned()
            .collect();
        if list_selectors.is_empty() {
            continue;
        }
        let hit = SelectorHit {
            selectors: list_selectors,
            app_id: String::new(),
            source: i32::from(HitSource::Network),
            detections: Vec::new(),
            ..SelectorHit::default()
        };
        let event = Event {
            at_unix_ms: ctx.now_unix_ms,
            kind: Some(event::Kind::Hit(hit)),
            ..Event::default()
        };
        let verdict = compiled.evaluate(ctx, &event);
        if verdict.decision() != Decision::Block {
            continue;
        }
        for selector in &flow.selects {
            let Some(slug) = selected_slug(bundle, selector) else {
                continue;
            };
            if !seen.insert(slug.to_owned()) {
                continue;
            }
            if let Some(index) = map_or_supplement_slug(&dir, slug) {
                let mut skip = super::skip_for(flow);
                for host in crate::list_allows::list_allow_skips(bundle, slug) {
                    if !skip.iter().any(|item| item.eq_ignore_ascii_case(&host)) {
                        skip.push(host);
                    }
                }
                out.push((slug.to_owned(), index, skip));
            }
        }
    }
    out
}

/// One selector per installed list whose index contains a `WebView` or address-bar host.
///
/// `WebView` hosts are read only when the web extension asks for them. An address bar is
/// read only when that browser companion is installed and its walk choice is on.
/// The same list selector is emitted once.
#[must_use]
pub(crate) fn webview_list_refs(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    nodes: &[super::WindowHost<'_>],
) -> Vec<SelectorRef> {
    let hosts = super::page_hosts(bundle, nodes);
    if hosts.is_empty() {
        return Vec::new();
    }
    let Some(dir) = super::noted_dir() else {
        return Vec::new();
    };
    let compiled = CompiledBundle::compile(bundle.clone());
    let mut refs = Vec::new();
    let mut seen = HashSet::new();
    for flow in &bundle.flows {
        if !flow_blocks(flow) {
            continue;
        }
        // Check if flow is active at this context using a synthetic list hit.
        let list_selectors: Vec<_> = flow
            .selects
            .iter()
            .filter(|s| {
                s.kind == super::LIST_KIND
                    && !s.key.is_empty()
                    && selected_slug(bundle, s).is_some()
            })
            .cloned()
            .collect();
        if list_selectors.is_empty() {
            continue;
        }
        let hit = SelectorHit {
            selectors: list_selectors,
            app_id: String::new(),
            source: i32::from(HitSource::Network),
            detections: Vec::new(),
            ..SelectorHit::default()
        };
        let event = Event {
            at_unix_ms: ctx.now_unix_ms,
            kind: Some(event::Kind::Hit(hit)),
            ..Event::default()
        };
        let verdict = compiled.evaluate(ctx, &event);
        if verdict.decision() != Decision::Block {
            continue;
        }
        for selector in &flow.selects {
            let key = (
                selector.extension_id.clone(),
                selector.kind.clone(),
                selector.key.clone(),
            );
            if seen.contains(&key) {
                continue;
            }
            let Some(slug) = selected_slug(bundle, selector) else {
                continue;
            };
            let Some(index) = map_slug(&dir, slug) else {
                continue;
            };
            if hosts.iter().any(|host| {
                !super::is_host_exempted(flow, host)
                    && !crate::list_allows::list_allows_host(bundle, slug, host)
                    && (index.contains(host) || list_source::is_collection_extra_host(slug, host))
            }) {
                seen.insert(key);
                refs.push(SelectorRef {
                    extension_id: selector.extension_id.clone(),
                    kind: selector.kind.clone(),
                    key: selector.key.clone(),
                    ..SelectorRef::default()
                });
            }
        }
    }
    refs
}

/// List selectors matching one browser navigation host. Unlike the accessibility walk this is
/// always enabled for a browser page check, independent of the `WebView` URL read setting.
#[must_use]
pub(crate) fn browser_page_list_refs(
    dir: &Path,
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    host: &str,
) -> Vec<SelectorRef> {
    let compiled = CompiledBundle::compile(bundle.clone());
    let mut refs = Vec::new();
    let mut seen = HashSet::new();
    for flow in &bundle.flows {
        if !flow_blocks(flow) || super::is_host_exempted(flow, host) {
            continue;
        }
        let list_selectors: Vec<_> = flow
            .selects
            .iter()
            .filter(|s| {
                s.kind == super::LIST_KIND
                    && !s.key.is_empty()
                    && selected_slug(bundle, s).is_some()
            })
            .cloned()
            .collect();
        if list_selectors.is_empty() {
            continue;
        }
        let event = Event {
            at_unix_ms: ctx.now_unix_ms,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: list_selectors,
                app_id: String::new(),
                source: i32::from(HitSource::Browser),
                detections: Vec::new(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        if compiled.evaluate(ctx, &event).decision() != Decision::Block {
            continue;
        }
        for selector in &flow.selects {
            let key = (
                selector.extension_id.clone(),
                selector.kind.clone(),
                selector.key.clone(),
            );
            if seen.contains(&key) {
                continue;
            }
            let Some(slug) = selected_slug(bundle, selector) else {
                continue;
            };
            let in_list = map_slug(dir, slug).is_some_and(|index| index.contains(host))
                || list_source::is_collection_extra_host(slug, host);
            if in_list && !crate::list_allows::list_allows_host(bundle, slug, host) {
                seen.insert(key);
                refs.push(SelectorRef {
                    extension_id: selector.extension_id.clone(),
                    kind: selector.kind.clone(),
                    key: selector.key.clone(),
                    ..SelectorRef::default()
                });
            }
        }
    }
    refs
}

/// Whether every installed list required by an active blocking flow has a readable index.
#[must_use]
pub(crate) fn browser_page_lists_ready(
    dir: &Path,
    bundle: &PolicyBundle,
    ctx: &EvalContext,
) -> bool {
    let compiled = CompiledBundle::compile(bundle.clone());
    for flow in &bundle.flows {
        if !flow_blocks(flow) {
            continue;
        }
        let selectors: Vec<_> = flow
            .selects
            .iter()
            .filter(|s| {
                s.kind == super::LIST_KIND
                    && !s.key.is_empty()
                    && selected_slug(bundle, s).is_some()
            })
            .cloned()
            .collect();
        if selectors.is_empty() {
            continue;
        }
        let event = Event {
            at_unix_ms: ctx.now_unix_ms,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: selectors.clone(),
                app_id: String::new(),
                source: i32::from(HitSource::Browser),
                detections: Vec::new(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        if compiled.evaluate(ctx, &event).decision() != Decision::Block {
            continue;
        }
        if selectors.iter().any(|selector| {
            selected_slug(bundle, selector).is_some_and(|slug| map_slug(dir, slug).is_none())
        }) {
            return false;
        }
    }
    true
}

pub(super) fn selected_slug<'a>(
    bundle: &PolicyBundle,
    selector: &'a SelectorRef,
) -> Option<&'a str> {
    if selector.kind != super::LIST_KIND {
        return None;
    }
    let slug = list_source::slug_of(&selector.extension_id)?;
    let key = selector.key.as_str();
    let known =
        key == slug || (slug == list_source::MEDIA_SLUG && list_source::fmhy_part(key).is_some());
    if !known || !extension_installed(bundle, &selector.extension_id) {
        return None;
    }
    Some(key)
}

fn extension_installed(bundle: &PolicyBundle, extension_id: &str) -> bool {
    bundle.extensions.iter().any(|row| {
        row.enabled
            && row
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == extension_id)
    })
}

/// Ids in `ids` whose index file maps. `None` when the list directory was not noted.
///
/// A stored id with no file, or a file that is not an index, is left out.
/// The returned ids are the coverage. The input list is not.
#[must_use]
pub(crate) fn mapped_list_ids(ids: &[String]) -> Option<Vec<String>> {
    let dir = super::noted_dir()?;
    let mut covered = Vec::new();
    for id in ids {
        if id.is_empty() {
            continue;
        }
        if map_slug(&dir, id).is_some() {
            covered.push(id.clone());
        }
    }
    Some(covered)
}

/// Index file name for one list selector key: `fmhy.idx` for the union,
/// `fmhy-<page>-<heading>.idx` for one FMHY heading, `<slug>.idx` for a Block List Project list.
fn index_name(slug: &str) -> Option<String> {
    if slug == list_source::MEDIA_SLUG {
        return Some("fmhy.idx".to_owned());
    }
    if let Some((page, heading)) = list_source::fmhy_part(slug) {
        return Some(format!("fmhy-{page}-{heading}.idx"));
    }
    Some(format!("{slug}.idx"))
}

pub(super) fn map_slug(dir: &Path, slug: &str) -> Option<lockin_netcore::HostIndex> {
    lockin_netcore::HostIndex::map(&super::list_path(dir, &index_name(slug)?))
}

fn map_or_supplement_slug(dir: &Path, slug: &str) -> Option<lockin_netcore::HostIndex> {
    let index = map_slug(dir, slug)?;
    let extras = list_source::collection_extra_hosts(slug);
    let missing: Vec<&str> = extras
        .iter()
        .copied()
        .filter(|extra| !index.contains(extra))
        .collect();
    if missing.is_empty() {
        return Some(index);
    }
    let mut merged: std::collections::BTreeSet<String> = index.host_list().into_iter().collect();
    for extra in missing {
        merged.insert(extra.to_owned());
    }
    let hosts: Vec<String> = merged.into_iter().collect();
    lockin_netcore::HostIndex::from_bytes(lockin_netcore::encode_hosts(&hosts)).or(Some(index))
}

fn flow_blocks(flow: &Flow) -> bool {
    if !flow.enabled {
        return false;
    }
    let Some(ladder) = flow.respond.as_ref() else {
        return true;
    };
    if ladder.steps.is_empty() {
        return true;
    }
    ladder
        .steps
        .iter()
        .rev()
        .find(|step| step.from_attempt <= 1 && step.gate.is_none())
        .is_some_and(|step| matches!(step.action, Some(response_step::Action::Block(_))))
}
