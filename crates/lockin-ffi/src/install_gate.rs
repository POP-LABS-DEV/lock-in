//! Verdicts for the selectors the Android install gate attaches.
//!
//! `evaluate` does not read browser status or [`lockin_proto::policy::v1::HitSource`].
//! A missing extension is the selector `lockin.builtin.apps` / `browser_extension` /
//! `missing` (see `InstallSelectors` in the enforcer). Once the extension is connected
//! that selector is absent. A site installed as an app still carries its host.

use lockin_policy::evaluate;
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Flow, HitSource, SelectorHit, Verdict, event,
};
use lockin_proto::sync::v1::PolicyBundle;

const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";

fn selector(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

fn block_flow(id: &str, extension_id: &str, kind: &str, key: &str) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![selector(extension_id, kind, key)],
        ..Flow::default()
    }
}

fn installed(id: &str, kind: &str, style: SelectorMatch) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            selectors: vec![SelectorSpec {
                kind: kind.to_owned(),
                r#match: i32::from(style),
                ..SelectorSpec::default()
            }],
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    }
}

fn rules() -> PolicyBundle {
    PolicyBundle {
        flows: vec![
            block_flow("browser-extension", APPS, "browser_extension", "missing"),
            block_flow("reddit", WEB, "host", "reddit.com"),
            block_flow("firefox-app", APPS, "app", "org.mozilla.firefox"),
        ],
        extensions: vec![
            installed(APPS, "app", SelectorMatch::Exact),
            installed(WEB, "host", SelectorMatch::DomainSuffix),
        ],
        ..PolicyBundle::default()
    }
}

fn verdict_for(selectors: Vec<SelectorRef>, source: HitSource) -> Verdict {
    let app_id = selectors
        .iter()
        .find(|selector| selector.kind == "app")
        .map(|selector| selector.key.clone())
        .unwrap_or_default();
    evaluate(
        &rules(),
        &EvalContext::default(),
        &Event {
            at_unix_ms: 1,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors,
                app_id,
                source: i32::from(source),
                ..SelectorHit::default()
            })),
            ..Event::default()
        },
    )
}

#[test]
fn missing_extension_selector_blocks() {
    let verdict = verdict_for(
        vec![
            selector(APPS, "app", "org.mozilla.firefox_beta"),
            selector(APPS, "browser_extension", "missing"),
        ],
        HitSource::Install,
    );
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "browser-extension");
}

#[test]
fn connected_hit_without_that_selector_still_blocks_a_user_app_rule() {
    let verdict = verdict_for(
        vec![selector(APPS, "app", "org.mozilla.firefox")],
        HitSource::Install,
    );
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "firefox-app");
}

#[test]
fn connected_catalog_browser_with_no_app_rule_is_allowed() {
    let verdict = verdict_for(
        vec![selector(APPS, "app", "org.mozilla.firefox_beta")],
        HitSource::Install,
    );
    assert_eq!(verdict.decision(), Decision::Allow);
    assert_eq!(verdict.flow_id, "");
}

#[test]
fn pwa_host_stays_blocked_without_the_extension_selector() {
    let verdict = verdict_for(
        vec![
            selector(APPS, "app", "org.chromium.webapk.a"),
            selector(WEB, "host", "old.reddit.com"),
        ],
        HitSource::Install,
    );
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "reddit");
}

#[test]
fn a_different_host_is_allowed() {
    let verdict = verdict_for(
        vec![
            selector(APPS, "app", "org.chromium.webapk.a"),
            selector(WEB, "host", "notreddit.com"),
        ],
        HitSource::Install,
    );
    assert_eq!(verdict.decision(), Decision::Allow);
}

#[test]
fn hit_source_does_not_change_the_verdict() {
    let selectors = vec![
        selector(APPS, "app", "org.mozilla.firefox_beta"),
        selector(APPS, "browser_extension", "missing"),
    ];
    let from_install = verdict_for(selectors.clone(), HitSource::Install);
    let from_foreground = verdict_for(selectors, HitSource::Foreground);
    assert_eq!(from_install.decision(), Decision::Block);
    assert_eq!(from_foreground.decision(), from_install.decision());
    assert_eq!(from_foreground.flow_id, from_install.flow_id);
}
