//! Selector matching. How a key compares is declared by the extension that owns the kind.
//!
//! A [`Matcher`] compiles those declarations once. Exact, case-insensitive, and prefix kinds live
//! in the selector index. Domain-suffix kinds live in their own table. Matching reads the tables
//! and does not walk the manifest list again.

use std::collections::{HashMap, HashSet};

use crate::web_select::{matches_web_refinement, split_host_and_path};
use lockin_proto::detect::v1::{CategorySet, Detection};
use lockin_proto::extension::v1::{InstalledExtension, SelectorMatch, SelectorRef};
use lockin_proto::policy::v1::{Flow, SelectMode, UniverseDomain};

/// Detections above their category threshold become selectors of this extension's "category" kind.
pub const DETECT_EXTENSION_ID: &str = "lockin.builtin.detect";
const CATEGORY_KIND: &str = "category";

/// Keyword blocking extension and kind.
pub const KEYWORD_EXTENSION: &str = "lockin.builtin.keyword";
pub const KEYWORD_KIND: &str = "keyword";

/// Host selectors on this id compare as a domain suffix. There is no web extension manifest.
const CORE_WEB: &str = "lockin.builtin.web";
const HOST_KIND: &str = "host";

pub struct Matcher {
    /// Match style for exact, case-insensitive, and prefix kinds, keyed by extension id then kind.
    index: HashMap<String, HashMap<String, SelectorMatch>>,
    /// Kinds whose keys compare as a domain or one of its subdomains.
    domain_suffix: HashMap<String, HashSet<String>>,
    /// Manifests read while compiling. Matching does not increment this.
    #[cfg(test)]
    manifest_scans: u32,
}

impl Matcher {
    pub fn new(extensions: &[InstalledExtension]) -> Self {
        let mut index: HashMap<String, HashMap<String, SelectorMatch>> = HashMap::new();
        let mut domain_suffix: HashMap<String, HashSet<String>> = HashMap::new();
        #[cfg(test)]
        let mut manifest_scans = 0;
        for installed in extensions {
            if !installed.enabled {
                continue;
            }
            let Some(manifest) = installed.manifest.as_ref() else {
                continue;
            };
            #[cfg(test)]
            {
                manifest_scans += 1;
            }
            for spec in &manifest.selectors {
                if kind_seen(&index, &domain_suffix, &manifest.id, &spec.kind) {
                    continue;
                }
                match spec.r#match() {
                    SelectorMatch::DomainSuffix => {
                        domain_suffix
                            .entry(manifest.id.clone())
                            .or_default()
                            .insert(spec.kind.clone());
                    }
                    other => {
                        index
                            .entry(manifest.id.clone())
                            .or_default()
                            .insert(spec.kind.clone(), stored_style(other));
                    }
                }
            }
        }
        Self {
            index,
            domain_suffix,
            #[cfg(test)]
            manifest_scans,
        }
    }

    #[cfg(test)]
    fn manifest_scans(&self) -> u32 {
        self.manifest_scans
    }

    pub(crate) fn style(&self, extension_id: &str, kind: &str) -> SelectorMatch {
        if self
            .domain_suffix
            .get(extension_id)
            .is_some_and(|kinds| kinds.contains(kind))
        {
            return SelectorMatch::DomainSuffix;
        }
        if let Some(style) = self
            .index
            .get(extension_id)
            .and_then(|kinds| kinds.get(kind))
            .copied()
        {
            return style;
        }
        if extension_id == CORE_WEB && kind == HOST_KIND {
            return SelectorMatch::DomainSuffix;
        }
        SelectorMatch::Exact
    }

    /// True when `hit` is the thing `wanted` points at.
    pub fn matches(&self, wanted: &SelectorRef, hit: &SelectorRef) -> bool {
        if !same_kind(wanted, hit) {
            return false;
        }
        // Special handling for keyword kind: match if hit.key is in wanted.params.keywords
        if wanted.extension_id == KEYWORD_EXTENSION && wanted.kind == KEYWORD_KIND {
            return keyword_keys_match(wanted, hit);
        }
        if is_web_host_selector(wanted) {
            let (wanted_host, _) = split_host_and_path(wanted);
            let (hit_host, _) = split_host_and_path(hit);
            if !web_hosts_match(wanted_host, hit_host) {
                return false;
            }
            return matches_web_refinement(wanted, hit, false);
        }
        if !keys_match(
            self.style(&wanted.extension_id, &wanted.kind),
            &wanted.key,
            &hit.key,
        ) {
            return false;
        }
        matches_web_refinement(wanted, hit, false)
    }

    fn matches_exception(&self, wanted: &SelectorRef, hit: &SelectorRef) -> bool {
        if !is_web_host_selector(wanted) {
            return self.matches(wanted, hit);
        }
        if !same_kind(wanted, hit) {
            return false;
        }
        let (wanted_host, _) = split_host_and_path(wanted);
        let (hit_host, _) = split_host_and_path(hit);
        if !web_hosts_match(wanted_host, hit_host) {
            return false;
        }
        matches_web_refinement(wanted, hit, true)
    }

    pub fn flow_matches(&self, flow: &Flow, hits: &[SelectorRef]) -> bool {
        if self.hit_is_excepted(flow, hits) {
            return false;
        }
        // save_flow omits adult from detects and may leave selects empty + LISTED.
        // Adult/five hits are still in scope for any screen-watch flow covering the app.
        if flow.screen_watch && adult_picture_hit(hits) && screen_watch_app_scope(self, flow, hits)
        {
            return true;
        }
        match flow.select_mode() {
            SelectMode::AllExceptListed
                if flow.tags.iter().any(|tag| {
                    tag == crate::night::NIGHT_APP_TAG || tag == crate::night::NIGHT_SITE_TAG
                }) =>
            {
                let app_scope = flow
                    .tags
                    .iter()
                    .any(|tag| tag == crate::night::NIGHT_APP_TAG);
                let mut surface_hits = hits
                    .iter()
                    .filter(|selector| {
                        if app_scope {
                            is_app_selector(selector)
                        } else {
                            is_web_host_selector(selector)
                        }
                    })
                    .peekable();
                surface_hits.peek().is_some()
                    && !surface_hits
                        .any(|hit| flow.selects.iter().any(|wanted| self.matches(wanted, hit)))
            }
            SelectMode::AllExceptListed if is_web_allowlist(flow) => hits.iter().any(|hit| {
                is_web_host_selector(hit)
                    && !flow
                        .selects
                        .iter()
                        .filter(|wanted| is_web_host_selector(wanted))
                        .any(|wanted| self.matches(wanted, hit))
            }),
            // Every installed app, except listed app selects and flow exceptions.
            // A keyword (or other non-app) select still has to hit. Lock-In and
            // Settings stay open so the rule can be turned off.
            SelectMode::AllExceptListed if is_installed_apps(flow) => {
                let extras: Vec<&SelectorRef> = flow
                    .selects
                    .iter()
                    .filter(|selector| !is_app_selector(selector))
                    .collect();
                let app_in = hits.iter().any(|hit| {
                    is_app_selector(hit)
                        && !everything_skips(&hit.key)
                        && !flow
                            .selects
                            .iter()
                            .any(|wanted| is_app_selector(wanted) && self.matches(wanted, hit))
                });
                if extras.is_empty() {
                    app_in
                } else {
                    app_in
                        && hits
                            .iter()
                            .any(|hit| extras.iter().any(|wanted| self.matches(wanted, hit)))
                }
            }
            // Nothing listed means nothing is exempt, so every hit is inside the block.
            SelectMode::AllExceptListed if flow.selects.is_empty() => !hits.is_empty(),
            SelectMode::AllExceptListed => hits.iter().any(|hit| {
                flow.selects.iter().any(|wanted| same_kind(wanted, hit))
                    && !flow.selects.iter().any(|wanted| self.matches(wanted, hit))
            }),
            SelectMode::Unspecified | SelectMode::Listed => {
                let has_keyword = flow.selects.iter().any(is_keyword_selector);
                let has_app_scope = flow.selects.iter().any(is_app_scope_selector);
                if has_keyword && has_app_scope {
                    let app_hit = hits.iter().any(|hit| {
                        flow.selects.iter().any(|wanted| {
                            is_app_scope_selector(wanted) && self.matches(wanted, hit)
                        })
                    });
                    let keyword_hit = hits.iter().any(|hit| {
                        flow.selects
                            .iter()
                            .any(|wanted| is_keyword_selector(wanted) && self.matches(wanted, hit))
                    });
                    let other_hit = hits.iter().any(|hit| {
                        flow.selects.iter().any(|wanted| {
                            !is_app_scope_selector(wanted)
                                && !is_keyword_selector(wanted)
                                && self.matches(wanted, hit)
                        })
                    });
                    (app_hit && keyword_hit) || other_hit
                } else {
                    hits.iter()
                        .any(|hit| flow.selects.iter().any(|wanted| self.matches(wanted, hit)))
                }
            }
        }
    }

    /// Whether a timed lockout for a screen-watch flow still binds `hits` without a fresh frame hit.
    ///
    /// Empty LISTED selects (all-apps) never match via [`Self::flow_matches`] until adult/five
    /// lands. An active lockout must still hold the covered app closed. An app or app-list
    /// select keeps every other app open. A category select alone does not narrow the apps.
    pub(crate) fn screen_watch_lockout_applies(&self, flow: &Flow, hits: &[SelectorRef]) -> bool {
        flow.screen_watch
            && !self.hit_is_excepted(flow, hits)
            && screen_watch_app_scope(self, flow, hits)
    }

    fn hit_is_excepted(&self, flow: &Flow, hits: &[SelectorRef]) -> bool {
        hits.iter().any(|hit| {
            flow.exceptions
                .iter()
                .any(|except| self.matches_exception(except, hit))
        })
    }
}

fn adult_picture_hit(hits: &[SelectorRef]) -> bool {
    hits.iter().any(|hit| {
        hit.extension_id == DETECT_EXTENSION_ID
            && hit.kind == CATEGORY_KIND
            && (hit.key == "adult" || hit.key == "five")
    })
}

fn screen_watch_app_scope(matcher: &Matcher, flow: &Flow, hits: &[SelectorRef]) -> bool {
    let scoped: Vec<&SelectorRef> = flow
        .selects
        .iter()
        .filter(|selector| selector.kind == "app" || selector.kind == "app_list")
        .collect();
    if scoped.is_empty() {
        return true;
    }
    hits.iter()
        .any(|hit| scoped.iter().any(|wanted| matcher.matches(wanted, hit)))
}

/// A screen-watch flow inspects its apps. The app switch is not the block.
///
/// Ordinary flows are ready on any match. A screen-watch flow is ready only
/// when a detection cleared its category line.
pub(crate) fn screen_content_ready(flow: &Flow, hits: &[SelectorRef]) -> bool {
    if !flow.screen_watch {
        return true;
    }
    hits.iter()
        .any(|hit| hit.extension_id == DETECT_EXTENSION_ID && hit.kind == CATEGORY_KIND)
}

fn kind_seen(
    index: &HashMap<String, HashMap<String, SelectorMatch>>,
    domain_suffix: &HashMap<String, HashSet<String>>,
    extension_id: &str,
    kind: &str,
) -> bool {
    index
        .get(extension_id)
        .is_some_and(|kinds| kinds.contains_key(kind))
        || domain_suffix
            .get(extension_id)
            .is_some_and(|kinds| kinds.contains(kind))
}

/// Unspecified compares as exact, matching the historical `keys_match` arm.
fn stored_style(style: SelectorMatch) -> SelectorMatch {
    match style {
        SelectorMatch::Unspecified | SelectorMatch::Exact => SelectorMatch::Exact,
        SelectorMatch::ExactIgnoreCase => SelectorMatch::ExactIgnoreCase,
        SelectorMatch::Prefix => SelectorMatch::Prefix,
        SelectorMatch::DomainSuffix => SelectorMatch::DomainSuffix,
    }
}

fn same_kind(a: &SelectorRef, b: &SelectorRef) -> bool {
    a.extension_id == b.extension_id && a.kind == b.kind
}

fn keys_match(style: SelectorMatch, wanted: &str, hit: &str) -> bool {
    match style {
        SelectorMatch::Unspecified | SelectorMatch::Exact => wanted == hit,
        SelectorMatch::ExactIgnoreCase => wanted.eq_ignore_ascii_case(hit),
        SelectorMatch::DomainSuffix => is_same_or_subdomain(hit, wanted),
        SelectorMatch::Prefix => hit.starts_with(wanted),
    }
}

/// Keyword matching: the flow selector's params.keywords contains pipe-separated keywords.
/// The hit selector's key is a single matched keyword. Match if hit is in wanted's list.
fn keyword_keys_match(wanted: &SelectorRef, hit: &SelectorRef) -> bool {
    if wanted.extension_id != KEYWORD_EXTENSION || wanted.kind != KEYWORD_KIND {
        return false;
    }
    if hit.extension_id != KEYWORD_EXTENSION || hit.kind != KEYWORD_KIND {
        return false;
    }
    let Some(keywords_param) = wanted.params.get("keywords") else {
        return false;
    };
    keywords_param
        .split('|')
        .any(|kw| kw.eq_ignore_ascii_case(&hit.key))
}

fn is_app_selector(selector: &SelectorRef) -> bool {
    selector.extension_id == "lockin.builtin.apps" && selector.kind == "app"
}

fn is_app_scope_selector(selector: &SelectorRef) -> bool {
    selector.extension_id == "lockin.builtin.apps"
        && (selector.kind == "app" || selector.kind == "app_list")
}

fn is_keyword_selector(selector: &SelectorRef) -> bool {
    selector.extension_id == KEYWORD_EXTENSION && selector.kind == KEYWORD_KIND
}

fn is_installed_apps(flow: &Flow) -> bool {
    flow.universe
        .as_ref()
        .is_some_and(|universe| universe.domain() == UniverseDomain::InstalledApps)
}

/// Packages an Every-app rule must not close. The phone stays recoverable.
fn everything_skips(app_id: &str) -> bool {
    matches!(
        app_id,
        "chrisalexanderpop.lockin.app"
            | "dev.lockin.v2"
            | "com.android.systemui"
            | "com.android.settings"
    ) || matches!(
        app_id.to_ascii_lowercase().as_str(),
        "lockin"
            | "dev.lockin.lockin"
            | "lockin-overlay"
            | "lockin-tray"
            | "lockind"
            | "lockin-native-host"
    )
}

fn is_web_host_selector(selector: &SelectorRef) -> bool {
    selector.extension_id == CORE_WEB && selector.kind == HOST_KIND
}

fn is_web_allowlist(flow: &Flow) -> bool {
    let supported_web = flow
        .universe
        .as_ref()
        .is_some_and(|u| u.domain() == UniverseDomain::SupportedWebOrigins);
    supported_web || (!flow.selects.is_empty() && flow.selects.iter().all(|s| s.kind == HOST_KIND))
}

pub(crate) fn web_hosts_match(wanted_host: &str, hit_host: &str) -> bool {
    let wanted_host = wanted_host.trim().trim_end_matches('.');
    let hit_host = hit_host.trim().trim_end_matches('.');
    if wanted_host.is_empty() || hit_host.is_empty() {
        return false;
    }
    if let Some(rest) = wanted_host.strip_prefix("*.")
        && !rest.contains(['*', '?'])
    {
        return !rest.is_empty() && is_same_or_subdomain(hit_host, rest);
    }
    if wanted_host.contains(['*', '?']) {
        return wildcard_host_matches(wanted_host, hit_host);
    }
    is_same_or_subdomain(hit_host, wanted_host)
}

pub(crate) fn wildcard_host_matches(pattern: &str, host: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let h: Vec<u8> = host.bytes().map(|b| b.to_ascii_lowercase()).collect();
    let (mut pi, mut hi) = (0usize, 0usize);
    let (mut star_pattern_idx, mut star_host_idx) = (None::<usize>, 0usize);
    while hi < h.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == h[hi]) {
            pi += 1;
            hi += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pattern_idx = Some(pi);
            star_host_idx = hi;
            pi += 1;
        } else if let Some(sp) = star_pattern_idx {
            pi = sp + 1;
            star_host_idx += 1;
            hi = star_host_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

pub(crate) fn is_same_or_subdomain(domain: &str, parent: &str) -> bool {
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

/// The hit's own selectors plus one category selector per detection that clears its threshold.
pub fn hit_selectors(
    selectors: &[SelectorRef],
    detections: &[Detection],
    categories: Option<&CategorySet>,
) -> Vec<SelectorRef> {
    let detected = detections.iter().filter_map(|detection| {
        let category = categories?
            .categories
            .iter()
            .find(|category| category.id == detection.category_id)?;
        (detection.confidence >= category.threshold).then(|| SelectorRef {
            extension_id: DETECT_EXTENSION_ID.to_owned(),
            kind: CATEGORY_KIND.to_owned(),
            key: category.id.clone(),
            ..SelectorRef::default()
        })
    });
    selectors.iter().cloned().chain(detected).collect()
}

#[cfg(test)]
mod tests {
    use lockin_proto::extension::v1::{ExtensionManifest, SelectorSpec};
    use lockin_proto::policy::v1::{Flow, SelectMode};

    use super::*;

    fn spec(kind: &str, style: SelectorMatch) -> SelectorSpec {
        SelectorSpec {
            kind: kind.into(),
            r#match: style.into(),
            ..SelectorSpec::default()
        }
    }

    fn selector(kind: &str, key: &str) -> SelectorRef {
        SelectorRef {
            extension_id: if kind == "host" {
                "lockin.builtin.web".into()
            } else {
                "styles.example".into()
            },
            kind: kind.into(),
            key: key.into(),
            ..SelectorRef::default()
        }
    }

    fn installed(selectors: Vec<SelectorSpec>) -> InstalledExtension {
        InstalledExtension {
            enabled: true,
            manifest: Some(ExtensionManifest {
                id: "styles.example".into(),
                selectors,
                ..ExtensionManifest::default()
            }),
            ..InstalledExtension::default()
        }
    }

    #[test]
    fn empty_allowlist_matches_every_hit() {
        let matcher = Matcher::new(&[]);
        let flow = Flow {
            select_mode: SelectMode::AllExceptListed.into(),
            ..Flow::default()
        };
        assert!(matcher.flow_matches(&flow, &[selector("app", "com.x")]));
        assert!(!matcher.flow_matches(&flow, &[]));
    }

    #[test]
    fn a_web_host_matches_a_subdomain_without_a_manifest() {
        let matcher = Matcher::new(&[]);
        let wanted = selector("host", "reddit.com");
        assert!(matcher.matches(&wanted, &selector("host", "old.reddit.com")));
        assert!(matcher.matches(&wanted, &selector("host", "reddit.com")));
        assert!(!matcher.matches(&wanted, &selector("host", "notreddit.com")));
        assert_eq!(
            matcher.style("lockin.builtin.web", "app"),
            SelectorMatch::Exact
        );
    }

    #[test]
    fn domain_suffix_covers_subdomains_only() {
        let style = SelectorMatch::DomainSuffix;
        assert!(keys_match(style, "reddit.com", "old.Reddit.com"));
        assert!(keys_match(style, "reddit.com", "reddit.com"));
        assert!(!keys_match(style, "reddit.com", "notreddit.com"));
    }

    #[test]
    fn repeated_matches_do_not_rescan_manifests() {
        let matcher = Matcher::new(&[
            InstalledExtension {
                enabled: false,
                manifest: Some(ExtensionManifest {
                    id: "ignored".into(),
                    selectors: vec![spec("host", SelectorMatch::Exact)],
                    ..ExtensionManifest::default()
                }),
                ..InstalledExtension::default()
            },
            installed(vec![
                spec("host", SelectorMatch::DomainSuffix),
                spec("path", SelectorMatch::Prefix),
                spec("app", SelectorMatch::Exact),
                spec("name", SelectorMatch::ExactIgnoreCase),
                spec("host", SelectorMatch::Exact),
            ]),
        ]);
        let scans = matcher.manifest_scans();
        assert_eq!(scans, 1);
        let wanted_host = selector("host", "reddit.com");
        let hit_host = selector("host", "old.reddit.com");
        let wanted_path = selector("path", "/r/");
        let hit_path = selector("path", "/r/all");
        let wanted_name = selector("name", "Reddit");
        let hit_name = selector("name", "reddit");
        for _ in 0..32 {
            assert!(matcher.matches(&wanted_host, &hit_host));
            assert!(!matcher.matches(&wanted_host, &selector("host", "notreddit.com")));
            assert!(matcher.matches(&wanted_path, &hit_path));
            assert!(matcher.matches(&wanted_name, &hit_name));
            assert!(matcher.matches(&selector("app", "com.x"), &selector("app", "com.x")));
            assert!(!matcher.matches(&selector("app", "com.x"), &selector("app", "com.y")));
        }
        assert_eq!(matcher.manifest_scans(), scans);
    }

    #[test]
    fn screen_watch_blocks_only_when_the_frame_has_content() {
        use crate::evaluate;
        use lockin_proto::detect::v1::{Category, CategorySet, Detection};
        use lockin_proto::extension::v1::SelectorRef;
        use lockin_proto::policy::v1::{
            BlockAction, Decision, EvalContext, Event, ResponseLadder, ResponseStep, SelectorHit,
            response_step,
        };
        use lockin_proto::sync::v1::PolicyBundle;

        fn app(key: &str) -> SelectorRef {
            SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: key.into(),
                ..SelectorRef::default()
            }
        }

        fn notes(screen_watch: bool) -> Flow {
            Flow {
                id: "notes".into(),
                enabled: true,
                screen_watch,
                selects: vec![app("com.example.notes")],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }
        }

        fn rules(screen_watch: bool) -> PolicyBundle {
            PolicyBundle {
                flows: vec![notes(screen_watch)],
                categories: Some(CategorySet {
                    categories: vec![Category {
                        id: "adult".into(),
                        threshold: 0.5,
                        ..Category::default()
                    }],
                    ..CategorySet::default()
                }),
                ..PolicyBundle::default()
            }
        }

        fn seen(app_id: &str, confidence: Option<f32>) -> Event {
            Event {
                at_unix_ms: 0,
                kind: Some(lockin_proto::policy::v1::event::Kind::Hit(SelectorHit {
                    selectors: vec![app(app_id)],
                    app_id: app_id.into(),
                    detections: confidence
                        .map(|confidence| Detection {
                            category_id: "adult".into(),
                            confidence,
                            ..Detection::default()
                        })
                        .into_iter()
                        .collect(),
                    ..SelectorHit::default()
                })),
                ..Event::default()
            }
        }

        let ctx = EvalContext::default();
        let watch = rules(true);
        assert_eq!(
            evaluate(&watch, &ctx, &seen("com.example.notes", None)).decision(),
            Decision::Allow
        );
        assert_eq!(
            evaluate(&watch, &ctx, &seen("com.example.notes", Some(0.1))).decision(),
            Decision::Allow
        );
        assert_eq!(
            evaluate(&watch, &ctx, &seen("com.example.notes", Some(0.9))).decision(),
            Decision::Block
        );
        assert_eq!(
            evaluate(&watch, &ctx, &seen("com.example.other", Some(0.9))).decision(),
            Decision::Allow
        );
        assert_eq!(
            evaluate(&rules(false), &ctx, &seen("com.example.notes", None)).decision(),
            Decision::Block
        );
    }

    #[test]
    fn keyword_blocking_matches_any_keyword_in_params() {
        use crate::evaluate;
        use lockin_proto::extension::v1::{
            ExtensionManifest, InstalledExtension, SelectorRef, SelectorSpec,
        };
        use lockin_proto::policy::v1::{
            BlockAction, Decision, EvalContext, Event, Flow, ResponseLadder, ResponseStep,
            SelectorHit, response_step,
        };
        use lockin_proto::sync::v1::PolicyBundle;

        fn keyword_flow(keywords: &str) -> Flow {
            Flow {
                id: "keyword-block".into(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.keyword".into(),
                    kind: "keyword".into(),
                    key: keywords.split('|').next().unwrap().into(),
                    params: [
                        ("keywords".into(), keywords.into()),
                        ("scanScope".into(), "all_except_exempt".into()),
                    ]
                    .into_iter()
                    .collect(),
                    ..SelectorRef::default()
                }],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }
        }

        fn hit_with_keyword(keyword: &str) -> Event {
            Event {
                at_unix_ms: 0,
                kind: Some(lockin_proto::policy::v1::event::Kind::Hit(SelectorHit {
                    selectors: vec![SelectorRef {
                        extension_id: "lockin.builtin.keyword".into(),
                        kind: "keyword".into(),
                        key: keyword.into(),
                        ..SelectorRef::default()
                    }],
                    app_id: "com.example.app".into(),
                    source: i32::from(lockin_proto::policy::v1::HitSource::Foreground),
                    ..SelectorHit::default()
                })),
                ..Event::default()
            }
        }

        let keyword_ext = InstalledExtension {
            enabled: true,
            manifest: Some(ExtensionManifest {
                id: "lockin.builtin.keyword".into(),
                version: "1".into(),
                display_name: "Keyword Blocking".into(),
                selectors: vec![SelectorSpec {
                    kind: "keyword".into(),
                    display_name: "Keyword".into(),
                    r#match: SelectorMatch::ExactIgnoreCase.into(),
                    ..SelectorSpec::default()
                }],
                ..ExtensionManifest::default()
            }),
            ..InstalledExtension::default()
        };
        let bundle = PolicyBundle {
            flows: vec![keyword_flow("gambling|casino|bet")],
            extensions: vec![keyword_ext],
            ..PolicyBundle::default()
        };
        let ctx = EvalContext::default();

        // First test the matcher directly
        let m = Matcher::new(&bundle.extensions);
        let flow = &bundle.flows[0];
        let hit_casino = hit_with_keyword("casino");
        let hit_selectors = match hit_casino.kind.as_ref().unwrap() {
            lockin_proto::policy::v1::event::Kind::Hit(h) => &h.selectors,
            _ => panic!("expected hit"),
        };
        eprintln!("DEBUG test: hit_selectors={hit_selectors:?}");
        let matched = m.flow_matches(flow, hit_selectors);
        eprintln!("DEBUG test: matcher.flow_matches = {matched}");
        assert!(matched, "matcher should match casino");

        // Match "casino" (middle keyword)
        assert_eq!(
            evaluate(&bundle, &ctx, &hit_with_keyword("casino")).decision(),
            Decision::Block
        );
        // Match "bet" (last keyword)
        assert_eq!(
            evaluate(&bundle, &ctx, &hit_with_keyword("bet")).decision(),
            Decision::Block
        );
        // Match "gambling" (first keyword)
        assert_eq!(
            evaluate(&bundle, &ctx, &hit_with_keyword("gambling")).decision(),
            Decision::Block
        );
        // Case insensitive
        assert_eq!(
            evaluate(&bundle, &ctx, &hit_with_keyword("CASINO")).decision(),
            Decision::Block
        );
        // No match
        assert_eq!(
            evaluate(&bundle, &ctx, &hit_with_keyword("shopping")).decision(),
            Decision::Allow
        );
    }

    fn host_with_path(key: &str, path: &str) -> SelectorRef {
        let mut s = selector("host", key);
        if !path.is_empty() {
            s.params.insert("path".into(), path.into());
        }
        s
    }

    #[test]
    fn wildcard_host_matching_covers_subdomains_prefixes_and_globs() {
        let matcher = Matcher::new(&[]);

        // *.domain matches domain and subdomains
        let star_dot = selector("host", "*.reddit.com");
        assert!(matcher.matches(&star_dot, &selector("host", "reddit.com")));
        assert!(matcher.matches(&star_dot, &selector("host", "old.reddit.com")));
        assert!(!matcher.matches(&star_dot, &selector("host", "notreddit.com")));

        // *.tld
        let casino = selector("host", "*.casino");
        assert!(matcher.matches(&casino, &selector("host", "bet.casino")));
        assert!(matcher.matches(&casino, &selector("host", "a.b.casino")));
        assert!(!matcher.matches(&casino, &selector("host", "casino.com")));

        // *substring*
        let anime = selector("host", "*anime*");
        assert!(matcher.matches(&anime, &selector("host", "gogoanime.tv")));
        assert!(matcher.matches(&anime, &selector("host", "ANIME.example.com")));
        assert!(!matcher.matches(&anime, &selector("host", "example.com")));

        // prefix.*
        let anime_tld = selector("host", "anime.*");
        assert!(matcher.matches(&anime_tld, &selector("host", "anime.com")));
        assert!(matcher.matches(&anime_tld, &selector("host", "anime.co.jp")));
        assert!(!matcher.matches(&anime_tld, &selector("host", "sub.anime.com")));

        // ? single-character wildcard
        let q = selector("host", "site?.com");
        assert!(matcher.matches(&q, &selector("host", "site1.com")));
        assert!(!matcher.matches(&q, &selector("host", "site12.com")));
    }

    #[test]
    fn inline_paths_and_path_exceptions_scope_host_matching() {
        let matcher = Matcher::new(&[]);

        // Blocking reddit.com/r/politics only blocks that path prefix
        let block_politics = Flow {
            id: "politics".into(),
            enabled: true,
            selects: vec![selector("host", "reddit.com/r/politics")],
            ..Flow::default()
        };
        assert!(matcher.flow_matches(
            &block_politics,
            &[host_with_path("reddit.com", "/r/politics")]
        ));
        assert!(matcher.flow_matches(
            &block_politics,
            &[host_with_path("reddit.com", "/r/politics/comments/1")]
        ));
        assert!(matcher.flow_matches(
            &block_politics,
            &[selector("host", "reddit.com/r/politics")]
        ));
        assert!(!matcher.flow_matches(&block_politics, &[host_with_path("reddit.com", "/r/rust")]));
        assert!(!matcher.flow_matches(&block_politics, &[selector("host", "reddit.com")]));

        // Explicit params["path"] wins over inline path in wanted
        let mut override_wanted = selector("host", "reddit.com/r/politics");
        override_wanted
            .params
            .insert("path".into(), "/r/news".into());
        assert!(matcher.matches(&override_wanted, &host_with_path("reddit.com", "/r/news")));
        assert!(!matcher.matches(
            &override_wanted,
            &host_with_path("reddit.com", "/r/politics")
        ));

        // Blocking reddit.com with exception reddit.com/r/rust
        let block_reddit_except_rust = Flow {
            id: "reddit".into(),
            enabled: true,
            selects: vec![selector("host", "reddit.com")],
            exceptions: vec![selector("host", "reddit.com/r/rust")],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(
            &block_reddit_except_rust,
            &[host_with_path("reddit.com", "/r/rust")]
        ));
        assert!(!matcher.flow_matches(
            &block_reddit_except_rust,
            &[host_with_path("old.reddit.com", "/r/rust/hot")]
        ));
        assert!(!matcher.flow_matches(
            &block_reddit_except_rust,
            &[selector("host", "reddit.com/r/rust")]
        ));
        assert!(matcher.flow_matches(
            &block_reddit_except_rust,
            &[host_with_path("reddit.com", "/r/all")]
        ));
        assert!(matcher.flow_matches(
            &block_reddit_except_rust,
            &[host_with_path("reddit.com", "/r/rusty")]
        ));
        assert!(matcher.flow_matches(&block_reddit_except_rust, &[selector("host", "reddit.com")]));
    }

    #[test]
    fn domain_and_wildcard_exceptions_override_hosts_wildcards_and_lists() {
        let matcher = Matcher::new(&[]);
        let list_selector = SelectorRef {
            extension_id: "lock-in.extension.list.streaming-sites".into(),
            kind: "list".into(),
            key: "streaming-sites".into(),
            ..SelectorRef::default()
        };

        // Host exception over parent domain & wildcard
        let flow_google = Flow {
            id: "google".into(),
            enabled: true,
            selects: vec![selector("host", "*google*")],
            exceptions: vec![selector("host", "docs.google.com")],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(&flow_google, &[selector("host", "docs.google.com")]));
        assert!(!matcher.flow_matches(&flow_google, &[selector("host", "sub.docs.google.com")]));
        assert!(matcher.flow_matches(&flow_google, &[selector("host", "drive.google.com")]));

        // Host and wildcard exceptions over site-list hits (hits carry both host and list)
        let flow_list = Flow {
            id: "list".into(),
            enabled: true,
            selects: vec![list_selector.clone()],
            exceptions: vec![
                selector("host", "docs.google.com"),
                selector("host", "*.edu"),
            ],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(
            &flow_list,
            &[selector("host", "docs.google.com"), list_selector.clone()]
        ));
        assert!(!matcher.flow_matches(
            &flow_list,
            &[selector("host", "cs.mit.edu"), list_selector.clone()]
        ));
        assert!(matcher.flow_matches(
            &flow_list,
            &[selector("host", "stream.example"), list_selector]
        ));
    }

    #[test]
    fn domain_allowlist_mode_blocks_unlisted_hosts_only() {
        use lockin_proto::policy::v1::{TargetUniverse, UniverseDomain};

        let matcher = Matcher::new(&[]);
        let app_chrome = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.android.chrome".into(),
            ..SelectorRef::default()
        };

        // Empty selects + SupportedWebOrigins blocks any host, never bare app hits
        let block_all_web = Flow {
            id: "web-lockdown".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            universe: Some(TargetUniverse {
                domain: UniverseDomain::SupportedWebOrigins.into(),
                ..TargetUniverse::default()
            }),
            ..Flow::default()
        };
        assert!(matcher.flow_matches(&block_all_web, &[selector("host", "example.com")]));
        assert!(!matcher.flow_matches(&block_all_web, std::slice::from_ref(&app_chrome)));
        assert!(!matcher.flow_matches(&block_all_web, &[]));

        // Allowlist with host + wildcard + exception
        let allowlist = Flow {
            id: "web-allowlist".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            universe: Some(TargetUniverse {
                domain: UniverseDomain::SupportedWebOrigins.into(),
                ..TargetUniverse::default()
            }),
            selects: vec![
                selector("host", "wikipedia.org"),
                selector("host", "*.edu"),
                selector("host", "reddit.com/r/rust"),
            ],
            exceptions: vec![selector("host", "docs.google.com")],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(&allowlist, &[selector("host", "en.wikipedia.org")]));
        assert!(!matcher.flow_matches(&allowlist, &[selector("host", "mit.edu")]));
        assert!(!matcher.flow_matches(&allowlist, &[selector("host", "docs.google.com")]));
        assert!(!matcher.flow_matches(&allowlist, &[host_with_path("reddit.com", "/r/rust")]));
        assert!(!matcher.flow_matches(
            &allowlist,
            &[app_chrome.clone(), selector("host", "en.wikipedia.org")]
        ));
        assert!(!matcher.flow_matches(&allowlist, std::slice::from_ref(&app_chrome)));

        assert!(matcher.flow_matches(&allowlist, &[selector("host", "youtube.com")]));
        assert!(matcher.flow_matches(&allowlist, &[host_with_path("reddit.com", "/r/all")]));
        assert!(matcher.flow_matches(&allowlist, &[app_chrome, selector("host", "youtube.com")]));

        // AllExceptListed with no universe set but all host selects also works as web allowlist
        let implicit_allowlist = Flow {
            id: "implicit-web".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            selects: vec![selector("host", "wikipedia.org")],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(&implicit_allowlist, &[selector("host", "wikipedia.org")]));
        assert!(matcher.flow_matches(&implicit_allowlist, &[selector("host", "youtube.com")]));
        assert!(!matcher.flow_matches(
            &implicit_allowlist,
            &[SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.example.app".into(),
                ..SelectorRef::default()
            }]
        ));
    }

    #[test]
    fn everything_mode_blocks_other_apps_and_keeps_lock_in_open() {
        use lockin_proto::policy::v1::{TargetUniverse, UniverseDomain};

        let matcher = Matcher::new(&[]);
        let everything = Flow {
            id: "all-apps".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            universe: Some(TargetUniverse {
                domain: UniverseDomain::InstalledApps.into(),
                ..TargetUniverse::default()
            }),
            exceptions: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.google.android.dialer".into(),
                ..SelectorRef::default()
            }],
            ..Flow::default()
        };
        let app = |id: &str| SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: id.into(),
            ..SelectorRef::default()
        };
        assert!(matcher.flow_matches(&everything, &[app("com.instagram.android")]));
        assert!(!matcher.flow_matches(&everything, &[app("com.google.android.dialer")]));
        assert!(!matcher.flow_matches(&everything, &[app("chrisalexanderpop.lockin.app")]));
        assert!(!matcher.flow_matches(&everything, &[app("com.android.settings")]));
        assert!(!matcher.flow_matches(&everything, &[selector("host", "example.com")]));

        let mut with_keyword = everything.clone();
        with_keyword.selects.push(SelectorRef {
            extension_id: KEYWORD_EXTENSION.into(),
            kind: KEYWORD_KIND.into(),
            key: "casino".into(),
            params: [("keywords".into(), "casino".into())].into(),
            ..SelectorRef::default()
        });
        let keyword = SelectorRef {
            extension_id: KEYWORD_EXTENSION.into(),
            kind: KEYWORD_KIND.into(),
            key: "casino".into(),
            ..SelectorRef::default()
        };
        assert!(!matcher.flow_matches(&with_keyword, &[app("com.instagram.android")]));
        assert!(matcher.flow_matches(
            &with_keyword,
            &[app("com.instagram.android"), keyword.clone()]
        ));
        assert!(!matcher.flow_matches(&with_keyword, &[app("com.google.android.dialer"), keyword]));
    }

    #[test]
    fn everything_mode_leaves_listed_apps_open() {
        use lockin_proto::policy::v1::{TargetUniverse, UniverseDomain};

        let matcher = Matcher::new(&[]);
        let everything = Flow {
            id: "all-except-lychnikon".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            universe: Some(TargetUniverse {
                domain: UniverseDomain::InstalledApps.into(),
                ..TargetUniverse::default()
            }),
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.chrisalexanderpop.lychnikon".into(),
                label: "Lychnikon".into(),
                ..SelectorRef::default()
            }],
            ..Flow::default()
        };
        let app = |id: &str| SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: id.into(),
            ..SelectorRef::default()
        };
        assert!(matcher.flow_matches(&everything, &[app("com.instagram.android")]));
        assert!(!matcher.flow_matches(&everything, &[app("com.chrisalexanderpop.lychnikon")]));
        assert!(!matcher.flow_matches(&everything, &[app("chrisalexanderpop.lockin.app")]));
        assert!(!matcher.flow_matches(&everything, &[app("com.android.settings")]));
    }

    #[test]
    fn listed_keyword_with_app_scope_requires_both_app_and_keyword() {
        let matcher = Matcher::new(&[]);
        let app_list_browsers = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app_list".into(),
            key: "browsers".into(),
            ..SelectorRef::default()
        };
        let kw_wanted = SelectorRef {
            extension_id: KEYWORD_EXTENSION.into(),
            kind: KEYWORD_KIND.into(),
            key: "porn".into(),
            params: [("keywords".into(), "porn|hentai".into())].into(),
            ..SelectorRef::default()
        };
        let flow = Flow {
            id: "browser-keywords".into(),
            enabled: true,
            select_mode: SelectMode::Listed.into(),
            selects: vec![app_list_browsers.clone(), kw_wanted],
            ..Flow::default()
        };
        let kw_hit = SelectorRef {
            extension_id: KEYWORD_EXTENSION.into(),
            kind: KEYWORD_KIND.into(),
            key: "hentai".into(),
            ..SelectorRef::default()
        };
        let app_zen = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "zen".into(),
            ..SelectorRef::default()
        };
        let app_discord = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "discord".into(),
            ..SelectorRef::default()
        };

        // Opening a browser without any keyword match must NOT trigger a keyword rule.
        assert!(!matcher.flow_matches(&flow, &[app_zen.clone(), app_list_browsers.clone()]));
        // Keyword match in a non-browser app must NOT trigger a browser-scoped keyword rule.
        assert!(!matcher.flow_matches(&flow, &[app_discord, kw_hit.clone()]));
        // Both browser scope and keyword hit DO trigger the rule.
        assert!(matcher.flow_matches(&flow, &[app_zen, app_list_browsers, kw_hit]));
    }

    #[test]
    fn social_app_allowlist_is_fail_closed_and_isolated_from_elements() {
        let ig = "lock-in.extension.social.instagram";
        let yt = "lock-in.extension.social.youtube";
        let matcher = Matcher::new(&[
            InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: ig.into(),
                    selectors: vec![
                        SelectorSpec {
                            kind: "surface".into(),
                            r#match: SelectorMatch::Exact.into(),
                            ..SelectorSpec::default()
                        },
                        SelectorSpec {
                            kind: "element".into(),
                            r#match: SelectorMatch::Exact.into(),
                            ..SelectorSpec::default()
                        },
                    ],
                    ..ExtensionManifest::default()
                }),
                ..InstalledExtension::default()
            },
            InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: yt.into(),
                    selectors: vec![SelectorSpec {
                        kind: "channel".into(),
                        r#match: SelectorMatch::ExactIgnoreCase.into(),
                        ..SelectorSpec::default()
                    }],
                    ..ExtensionManifest::default()
                }),
                ..InstalledExtension::default()
            },
        ]);

        let dm_only = Flow {
            id: "ig-dm-only".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            selects: vec![
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "surface".into(),
                    key: "direct_inbox".into(),
                    ..SelectorRef::default()
                },
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "surface".into(),
                    key: "direct_thread".into(),
                    ..SelectorRef::default()
                },
            ],
            ..Flow::default()
        };

        // Allowed screen + inline UI element visible must NOT trip the page allowlist.
        assert!(!matcher.flow_matches(
            &dm_only,
            &[
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "surface".into(),
                    key: "direct_inbox".into(),
                    ..SelectorRef::default()
                },
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "element".into(),
                    key: "reels_tab".into(),
                    ..SelectorRef::default()
                },
            ],
        ));

        // Unmapped screen inside Instagram emits __unknown__ and MUST fail closed.
        assert!(matcher.flow_matches(
            &dm_only,
            &[SelectorRef {
                extension_id: ig.into(),
                kind: "surface".into(),
                key: "__unknown__".into(),
                ..SelectorRef::default()
            }],
        ));

        // Layered modal over an allowed thread MUST trigger allowlist (steer BACK).
        assert!(matcher.flow_matches(
            &dm_only,
            &[
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "surface".into(),
                    key: "direct_thread".into(),
                    ..SelectorRef::default()
                },
                SelectorRef {
                    extension_id: ig.into(),
                    kind: "surface".into(),
                    key: "comments".into(),
                    ..SelectorRef::default()
                },
            ],
        ));

        // YouTube channel allowlist is case-insensitive and fail-closed on __unknown__.
        let yt_channels = Flow {
            id: "yt-channels-only".into(),
            enabled: true,
            select_mode: SelectMode::AllExceptListed.into(),
            selects: vec![SelectorRef {
                extension_id: yt.into(),
                kind: "channel".into(),
                key: "veritasium".into(),
                ..SelectorRef::default()
            }],
            ..Flow::default()
        };
        assert!(!matcher.flow_matches(
            &yt_channels,
            &[SelectorRef {
                extension_id: yt.into(),
                kind: "channel".into(),
                key: "Veritasium".into(),
                ..SelectorRef::default()
            }],
        ));
        assert!(matcher.flow_matches(
            &yt_channels,
            &[SelectorRef {
                extension_id: yt.into(),
                kind: "channel".into(),
                key: "__unknown__".into(),
                ..SelectorRef::default()
            }],
        ));
    }
}
