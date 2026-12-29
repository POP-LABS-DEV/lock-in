//! Keyword lists are scoped by scan settings and effective browser response.

use std::collections::{BTreeMap, BTreeSet};

use lockin_proto::commitment::v1::edit_op;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::Flow;

use crate::select::{KEYWORD_EXTENSION, KEYWORD_KIND};

const KEYWORDS: &str = "keywords";
pub(crate) const SCAN_SCOPE: &str = "scanScope";
pub(crate) const SCAN_PACKAGES: &str = "scanPackages";
pub(crate) const EXEMPT_PACKAGES: &str = "exemptPackages";
pub(crate) const BROWSER_ENFORCEMENT: &str = "browserEnforcement";
pub(crate) const SMART_FILTER: &str = "smart_filter";

pub(crate) fn is_smart(selector: &SelectorRef) -> bool {
    selector
        .params
        .get(BROWSER_ENFORCEMENT)
        .is_some_and(|mode| mode == SMART_FILTER)
}

pub(crate) fn is_keyword_selector(selector: &SelectorRef) -> bool {
    selector.extension_id == KEYWORD_EXTENSION && selector.kind == KEYWORD_KIND
}

type Scan = [String; 3];

fn scan(selector: &SelectorRef) -> Scan {
    [
        selector
            .params
            .get(SCAN_SCOPE)
            .cloned()
            .unwrap_or_else(|| "all_except_exempt".into()),
        selector
            .params
            .get(SCAN_PACKAGES)
            .cloned()
            .unwrap_or_default(),
        selector
            .params
            .get(EXEMPT_PACKAGES)
            .cloned()
            .unwrap_or_default(),
    ]
}

pub(crate) fn keyword_words(selector: &SelectorRef) -> Vec<String> {
    let mut words = Vec::new();
    if let Some(raw) = selector.params.get(KEYWORDS) {
        for word in raw.split('|') {
            let word = word.trim();
            if !word.is_empty() && !words.iter().any(|kept| kept == word) {
                words.push(word.to_owned());
            }
        }
    }
    if words.is_empty() && !selector.key.is_empty() {
        words.push(selector.key.clone());
    }
    words
}

#[derive(Default)]
struct Coverage<'a> {
    strict: BTreeSet<&'a str>,
    smart: BTreeSet<&'a str>,
}

fn coverage(selectors: &[SelectorRef]) -> BTreeMap<Scan, Coverage<'_>> {
    let mut scans = BTreeMap::<Scan, Coverage>::new();
    for selector in selectors.iter().filter(|s| is_keyword_selector(s)) {
        // The browser reads params, not the preview key. Keeping only the key
        // cannot prove a previously enforced word is still present.
        let Some(raw) = selector.params.get(KEYWORDS) else {
            continue;
        };
        let scope = scans.entry(scan(selector)).or_default();
        let words = if is_smart(selector) {
            &mut scope.smart
        } else {
            &mut scope.strict
        };
        words.extend(
            raw.split('|')
                .map(str::trim)
                .filter(|word| !word.is_empty()),
        );
    }
    scans
}

/// Strict coverage subsumes smart coverage, never the reverse. When a word
/// moves between lists, hold a weakening replacement as one unit. Otherwise
/// keep independent additions in the other list, even on cancellation.
fn hold_lists(before: &Coverage, after: &Coverage) -> Vec<(bool, String)> {
    let lost_strict: BTreeSet<_> = before.strict.difference(&after.strict).copied().collect();
    let lost_smart: BTreeSet<_> = before.smart.difference(&after.smart).copied().collect();
    let downgrade = !lost_strict.is_disjoint(&after.smart);
    let upgrade = !lost_smart.is_disjoint(&after.strict);
    let removed = lost_strict
        .union(&lost_smart)
        .copied()
        .filter(|word| !after.strict.contains(word) && !after.smart.contains(word))
        .collect::<Vec<_>>();
    if !downgrade && removed.is_empty() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    if downgrade {
        notes.push("Use Smart Filter instead of Strict Block in browsers.".to_owned());
    }
    if !removed.is_empty() {
        notes.push(format!("Stop blocking {}.", removed.join(", ")));
    }
    [
        (false, !lost_strict.is_empty()),
        (true, !lost_smart.is_empty()),
    ]
    .into_iter()
    .filter(|(_, lost)| *lost || upgrade || downgrade)
    .map(|(smart, _)| (smart, notes.join(" ")))
    .collect()
}

/// Hold both sides of a weakening replacement together. A word may move between
/// modes, so neither new list may overwrite the old one before the challenge.
pub(crate) fn keyword_edits(
    current: &[SelectorRef],
    proposed: &[SelectorRef],
) -> Vec<(usize, String, edit_op::Body)> {
    let mut after = coverage(proposed);
    let mut held = BTreeMap::new();
    for (scope, words) in coverage(current) {
        let next = after.remove(&scope).unwrap_or_default();
        for (smart, note) in hold_lists(&words, &next) {
            held.insert((scope.clone(), smart), note);
        }
    }
    let mut edits = Vec::new();
    if held.is_empty() {
        return edits;
    }
    for (selectors, other, add) in [(current, proposed, false), (proposed, current, true)] {
        for (index, selector) in selectors.iter().enumerate() {
            if !is_keyword_selector(selector) || other.contains(selector) {
                continue;
            }
            if let Some(note) = held.get(&(scan(selector), is_smart(selector))) {
                let body = if add {
                    edit_op::Body::AddSelector(selector.clone())
                } else {
                    edit_op::Body::RemoveSelector(selector.clone())
                };
                edits.push((index, note.clone(), body));
            }
        }
    }
    edits
}

/// Collapse duplicate lists only within one scan scope and browser mode.
pub fn merge_keyword_selects(flow: &mut Flow) {
    let mut merged: Vec<SelectorRef> = Vec::new();
    let mut slots = BTreeMap::<(Scan, bool), usize>::new();
    for selector in flow.selects.drain(..) {
        if !is_keyword_selector(&selector) {
            merged.push(selector);
            continue;
        }
        let slot = (scan(&selector), is_smart(&selector));
        if let Some(index) = slots.get(&slot).copied() {
            let mut words = keyword_words(&merged[index]);
            for word in keyword_words(&selector) {
                if !words.iter().any(|kept| kept == &word) {
                    words.push(word);
                }
            }
            write_keyword_words(&mut merged[index], &words);
        } else {
            slots.insert(slot, merged.len());
            merged.push(selector);
        }
    }
    flow.selects = merged;
}

pub(crate) fn write_keyword_words(selector: &mut SelectorRef, words: &[String]) {
    selector.params.insert(KEYWORDS.to_owned(), words.join("|"));
    selector.key = words.first().cloned().unwrap_or_default();
    let preview = words.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    let suffix = if words.len() > 3 { "..." } else { "" };
    selector.label = if words.is_empty() {
        "Keywords".to_owned()
    } else {
        format!("Keywords: {preview}{suffix}")
    };
}
