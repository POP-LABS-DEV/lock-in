//! Flow index built with a bundle and reused for every later event.
//!
//! [`Matcher`] records how each kind compares. This index records which flows name which keys,
//! so a hit does not walk the whole flow list. Flows that cannot be keyed (an allow-list mode)
//! stay on a short list that is still checked with [`Matcher::flow_matches`].

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use lockin_proto::extension::v1::{SelectorMatch, SelectorRef};
use lockin_proto::policy::v1::{EvalContext, Event, SelectMode, Verdict};
use lockin_proto::sync::v1::PolicyBundle;

use crate::select::Matcher;

type KeyMap = HashMap<String, HashMap<String, HashMap<String, Vec<usize>>>>;

pub(crate) struct FlowIndex {
    matcher: Matcher,
    exact: KeyMap,
    domain: KeyMap,
    ignore_case: KeyMap,
    prefix: HashMap<String, HashMap<String, Vec<(String, usize)>>>,
    always: Vec<usize>,
}

impl FlowIndex {
    pub(crate) fn build(bundle: &PolicyBundle) -> Self {
        let matcher = Matcher::new(&bundle.extensions);
        let mut index = Self {
            matcher,
            exact: KeyMap::new(),
            domain: KeyMap::new(),
            ignore_case: KeyMap::new(),
            prefix: HashMap::new(),
            always: Vec::new(),
        };
        for (flow_index, flow) in bundle.flows.iter().enumerate() {
            if !flow.enabled {
                continue;
            }
            if flow.select_mode() == SelectMode::AllExceptListed {
                index.always.push(flow_index);
                continue;
            }
            // Phone screen-watch often has empty LISTED selects (adult omitted).
            // Keep those flows as candidates so adult/five hits can still fire them.
            if flow.screen_watch {
                index.always.push(flow_index);
            }
            for wanted in &flow.selects {
                index.insert(flow_index, wanted);
            }
            for branch in &flow.punishments {
                for wanted in &branch.targets {
                    index.insert(flow_index, wanted);
                }
            }
        }
        index
    }

    pub(crate) fn matcher(&self) -> &Matcher {
        &self.matcher
    }

    pub(crate) fn candidates(&self, hits: &[SelectorRef]) -> Vec<usize> {
        let mut found = HashSet::new();
        for hit in hits {
            self.collect(hit, &mut found);
        }
        found.extend(self.always.iter().copied());
        let mut ordered: Vec<usize> = found.into_iter().collect();
        ordered.sort_unstable();
        ordered
    }

    fn insert(&mut self, flow_index: usize, wanted: &SelectorRef) {
        let extension = wanted.extension_id.as_str();
        let kind = wanted.kind.as_str();
        let style = self.matcher.style(extension, kind);

        // Special handling for keyword kind: index under all keywords in params
        if extension == crate::select::KEYWORD_EXTENSION && kind == crate::select::KEYWORD_KIND {
            if let Some(keywords_param) = wanted.params.get("keywords") {
                for keyword in keywords_param.split('|') {
                    let keyword_lower = keyword.to_ascii_lowercase();
                    push_key(
                        &mut self.ignore_case,
                        extension,
                        kind,
                        keyword_lower,
                        flow_index,
                    );
                }
            }
            return;
        }

        match style {
            SelectorMatch::DomainSuffix => {
                let (host, _) = crate::web_select::split_host_and_path(wanted);
                let host = host.trim().trim_end_matches('.');
                if host.is_empty() {
                    return;
                }
                if host.contains(['*', '?']) {
                    if let Some(rest) = host.strip_prefix("*.")
                        && !rest.contains(['*', '?'])
                    {
                        if !rest.is_empty() {
                            push_key(
                                &mut self.domain,
                                extension,
                                kind,
                                rest.to_ascii_lowercase(),
                                flow_index,
                            );
                        }
                    } else if !self.always.contains(&flow_index) {
                        self.always.push(flow_index);
                    }
                } else {
                    push_key(
                        &mut self.domain,
                        extension,
                        kind,
                        host.to_ascii_lowercase(),
                        flow_index,
                    );
                }
            }
            SelectorMatch::ExactIgnoreCase => push_key(
                &mut self.ignore_case,
                extension,
                kind,
                wanted.key.to_ascii_lowercase(),
                flow_index,
            ),
            SelectorMatch::Prefix => {
                self.prefix
                    .entry(extension.to_owned())
                    .or_default()
                    .entry(kind.to_owned())
                    .or_default()
                    .push((wanted.key.clone(), flow_index));
            }
            SelectorMatch::Exact | SelectorMatch::Unspecified => push_key(
                &mut self.exact,
                extension,
                kind,
                wanted.key.clone(),
                flow_index,
            ),
        }
    }

    fn collect(&self, hit: &SelectorRef, found: &mut HashSet<usize>) {
        let extension = hit.extension_id.as_str();
        let kind = hit.kind.as_str();
        let key = hit.key.as_str();
        extend(found, lookup(&self.exact, extension, kind, key));
        let lower = ascii_lower(key);
        extend(
            found,
            lookup(&self.ignore_case, extension, kind, lower.as_ref()),
        );
        if let Some(prefixes) = self.prefix.get(extension).and_then(|kinds| kinds.get(kind)) {
            for (prefix, flow_index) in prefixes {
                if key.starts_with(prefix) {
                    found.insert(*flow_index);
                }
            }
        }
        let Some(domains) = self.domain.get(extension).and_then(|kinds| kinds.get(kind)) else {
            return;
        };
        let (hit_host, _) = crate::web_select::split_host_and_path(hit);
        let hit_lower = ascii_lower(hit_host.trim().trim_end_matches('.'));
        let mut rest = hit_lower.as_ref();
        loop {
            extend(found, domains.get(rest).map(Vec::as_slice));
            match rest.find('.') {
                Some(dot) => rest = &rest[dot + 1..],
                None => break,
            }
        }
    }
}

fn push_key(map: &mut KeyMap, extension: &str, kind: &str, key: String, flow_index: usize) {
    map.entry(extension.to_owned())
        .or_default()
        .entry(kind.to_owned())
        .or_default()
        .entry(key)
        .or_default()
        .push(flow_index);
}

fn lookup<'a>(map: &'a KeyMap, extension: &str, kind: &str, key: &str) -> Option<&'a [usize]> {
    map.get(extension)
        .and_then(|kinds| kinds.get(kind))
        .and_then(|keys| keys.get(key))
        .map(Vec::as_slice)
}

fn extend(found: &mut HashSet<usize>, flows: Option<&[usize]>) {
    if let Some(flows) = flows {
        found.extend(flows.iter().copied());
    }
}

fn ascii_lower(value: &str) -> Cow<'_, str> {
    if value.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(value.to_ascii_lowercase())
    } else {
        Cow::Borrowed(value)
    }
}

/// A [`PolicyBundle`] plus the flow index for its selectors.
///
/// Build this when the bundle bytes change. [`CompiledBundle::evaluate`] does not rebuild it.
pub struct CompiledBundle {
    bundle: PolicyBundle,
    index: FlowIndex,
}

impl CompiledBundle {
    /// Indexes `bundle`. Night plans are compiled first. The value is pure: no IO and no clock.
    #[must_use]
    pub fn compile(mut bundle: PolicyBundle) -> Self {
        crate::compile_nights(&mut bundle);
        let index = FlowIndex::build(&bundle);
        Self { bundle, index }
    }

    /// Same result as [`crate::evaluate`] for this bundle, without compiling again.
    #[must_use]
    pub fn evaluate(&self, ctx: &EvalContext, event: &Event) -> Verdict {
        crate::evaluate_indexed(&self.bundle, &self.index, ctx, event)
    }

    /// Evaluates a screen-watch cascade frame against screen-watch and screen-detection flows only,
    /// so background screen scans never fire unrelated app-launch rules on clean frames.
    #[must_use]
    pub(crate) fn evaluate_screen(&self, ctx: &EvalContext, event: &Event) -> Verdict {
        crate::evaluate_screen_indexed(&self.bundle, &self.index, ctx, event)
    }

    /// The bundle this index was built from.
    #[must_use]
    pub fn bundle(&self) -> &PolicyBundle {
        &self.bundle
    }
}

#[cfg(test)]
mod tests {
    use super::CompiledBundle;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Decision, EvalContext, Event, Flow, ResponseLadder, ResponseStep, SelectMode,
        SelectorHit, TargetUniverse, UniverseDomain, event, response_step,
    };
    use lockin_proto::sync::v1::PolicyBundle;

    fn web_host(key: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: "host".to_owned(),
            key: key.to_owned(),
            ..SelectorRef::default()
        }
    }

    fn web_hit_event(host: SelectorRef) -> Event {
        Event {
            at_unix_ms: 1_000_000,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![host],
                app_id: "org.mozilla.firefox".to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        }
    }

    fn block_ladder() -> Option<ResponseLadder> {
        Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        })
    }

    #[test]
    fn compiled_bundle_evaluates_wildcards_inline_paths_and_allowlists() {
        let mut path_host = web_host("reddit.com");
        path_host
            .params
            .insert("path".to_owned(), "/r/rust".to_owned());

        let bundle = PolicyBundle {
            flows: vec![
                Flow {
                    id: "wildcard-anime".to_owned(),
                    enabled: true,
                    selects: vec![web_host("*anime*")],
                    respond: block_ladder(),
                    ..Flow::default()
                },
                Flow {
                    id: "reddit-path".to_owned(),
                    enabled: true,
                    selects: vec![web_host("reddit.com/r/politics")],
                    respond: block_ladder(),
                    ..Flow::default()
                },
                Flow {
                    id: "allowlist".to_owned(),
                    enabled: true,
                    select_mode: SelectMode::AllExceptListed.into(),
                    universe: Some(TargetUniverse {
                        domain: UniverseDomain::SupportedWebOrigins.into(),
                        ..TargetUniverse::default()
                    }),
                    selects: vec![web_host("wikipedia.org"), path_host],
                    respond: block_ladder(),
                    ..Flow::default()
                },
            ],
            ..PolicyBundle::default()
        };

        let compiled = CompiledBundle::compile(bundle);
        let ctx = EvalContext {
            now_unix_ms: 1_000_000,
            ..EvalContext::default()
        };

        // Wildcard *anime* fires through FlowIndex::always.
        let anime_verdict = compiled.evaluate(&ctx, &web_hit_event(web_host("myanime.to")));
        assert_eq!(anime_verdict.decision, i32::from(Decision::Block));
        assert_eq!(anime_verdict.flow_id, "allowlist");
        assert!(
            anime_verdict
                .contributing_flow_ids
                .contains(&"wildcard-anime".to_owned())
        );

        // Listed allowlist domain is allowed.
        let wiki_verdict = compiled.evaluate(&ctx, &web_hit_event(web_host("en.wikipedia.org")));
        assert_eq!(wiki_verdict.decision, i32::from(Decision::Allow));

        // Listed allowlist domain + path (reddit.com/r/rust) is allowed, while another path is blocked by allowlist + path rule.
        let mut allowed_reddit = web_host("reddit.com");
        allowed_reddit
            .params
            .insert("path".to_owned(), "/r/rust/comments/123".to_owned());
        let allowed_reddit_verdict = compiled.evaluate(&ctx, &web_hit_event(allowed_reddit));
        assert_eq!(allowed_reddit_verdict.decision, i32::from(Decision::Allow));

        let politics_verdict = compiled.evaluate(
            &ctx,
            &web_hit_event(web_host("old.reddit.com/r/politics/hot")),
        );
        assert_eq!(politics_verdict.decision, i32::from(Decision::Block));
        assert!(
            politics_verdict
                .contributing_flow_ids
                .contains(&"reddit-path".to_owned())
        );
    }
}
