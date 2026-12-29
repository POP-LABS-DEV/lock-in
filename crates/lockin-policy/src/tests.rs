use super::*;
use lockin_proto::commitment::v1::{FlowGrant, Grant, GrantScope};
use lockin_proto::detect::v1::{Category, CategorySet, Detection};
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::policy::v1::{
    BlockAction, FlowAttempts, ReflectAction, ResponseLadder, SelectMode, SelectorHit, WarnAction,
    response_step,
};

const WEB: &str = "lockin.builtin.web";
const APPS: &str = "lockin.builtin.apps";

fn selector(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.into(),
        kind: kind.into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn step(from_attempt: i32, action: response_step::Action) -> ResponseStep {
    ResponseStep {
        from_attempt,
        action: Some(action),
        ..ResponseStep::default()
    }
}

fn flow(id: &str, selects: Vec<SelectorRef>, steps: Vec<ResponseStep>) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects,
        respond: Some(ResponseLadder {
            steps,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn bundle(flows: Vec<Flow>) -> PolicyBundle {
    PolicyBundle {
        flows,
        ..PolicyBundle::default()
    }
}

fn hit(selectors: Vec<SelectorRef>) -> Event {
    Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn block() -> response_step::Action {
    response_step::Action::Block(BlockAction::default())
}

#[test]
fn no_match_allows() {
    let verdict = evaluate(
        &PolicyBundle::default(),
        &EvalContext::default(),
        &hit(vec![selector(APPS, "app", "com.instagram.android")]),
    );
    assert_eq!(verdict.decision(), Decision::Allow);
    assert_eq!(verdict.flow_id, "");
}

#[test]
fn strictest_flow_wins_regardless_of_order() {
    let app = || vec![selector(APPS, "app", "com.x")];
    let warn = flow(
        "warn",
        app(),
        vec![step(1, response_step::Action::Warn(WarnAction {}))],
    );
    let block = flow("block", app(), vec![step(1, block())]);
    for flows in [vec![warn.clone(), block.clone()], vec![block, warn]] {
        let verdict = evaluate(&bundle(flows), &EvalContext::default(), &hit(app()));
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "block");
        assert_eq!(verdict.contributing_flow_ids, ["block", "warn"]);
    }
}

#[test]
fn host_selectors_use_the_manifest_match_style() {
    let reddit = flow("reddit", vec![selector(WEB, "host", "reddit.com")], vec![]);
    let rules = bundle(vec![reddit]);
    let check = |host: &str| {
        evaluate(
            &rules,
            &EvalContext::default(),
            &hit(vec![selector(WEB, "host", host)]),
        )
        .decision()
    };
    assert_eq!(check("old.reddit.com"), Decision::Block);
    assert_eq!(check("notreddit.com"), Decision::Allow);
}

#[test]
fn ladder_escalates_with_attempts() {
    let target = || vec![selector(APPS, "app", "com.x")];
    let ladder = flow(
        "x",
        target(),
        vec![
            step(
                1,
                response_step::Action::Reflect(ReflectAction { seconds: 30 }),
            ),
            step(3, block()),
        ],
    );
    let rules = bundle(vec![ladder]);
    let after = |count: i32| EvalContext {
        attempts: vec![FlowAttempts {
            flow_id: "x".into(),
            count,
            window_started_unix_ms: 0,
        }],
        ..EvalContext::default()
    };
    assert_eq!(
        evaluate(&rules, &after(0), &hit(target())).decision(),
        Decision::Friction
    );
    assert_eq!(
        evaluate(&rules, &after(2), &hit(target())).decision(),
        Decision::Block
    );
}

#[test]
fn allowlist_blocks_everything_of_the_kind_except_listed() {
    let mut only_anki = flow("focus", vec![selector(APPS, "app", "net.ankiweb")], vec![]);
    only_anki.select_mode = SelectMode::AllExceptListed.into();
    let rules = bundle(vec![only_anki]);
    let open = |app: &str| {
        evaluate(
            &rules,
            &EvalContext::default(),
            &hit(vec![selector(APPS, "app", app)]),
        )
        .decision()
    };
    assert_eq!(open("net.ankiweb"), Decision::Allow);
    assert_eq!(open("com.reddit"), Decision::Block);
}

#[test]
fn flow_grant_suspends_the_flow() {
    let target = || vec![selector(APPS, "app", "com.x")];
    let rules = bundle(vec![flow("x", target(), vec![])]);
    let ctx = EvalContext {
        now_unix_ms: 10,
        grants: vec![Grant {
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::Flow(FlowGrant {
                    flow_id: "x".into(),
                })),
            }),
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 20,
            ..Grant::default()
        }],
        ..EvalContext::default()
    };
    assert_eq!(
        evaluate(&rules, &ctx, &hit(target())).decision(),
        Decision::Allow
    );
}

#[test]
fn detections_over_threshold_become_category_selectors() {
    let gambling = selector(DETECT_EXTENSION_ID, "category", "gambling");
    let mut rules = bundle(vec![flow("gambling", vec![gambling], vec![])]);
    rules.categories = Some(CategorySet {
        categories: vec![Category {
            id: "gambling".into(),
            threshold: 0.7,
            ..Category::default()
        }],
        ..CategorySet::default()
    });
    let seen = |confidence: f32| Event {
        at_unix_ms: 0,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: "dev.someone.unknown".into(),
            detections: vec![Detection {
                category_id: "gambling".into(),
                confidence,
                ..Detection::default()
            }],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let ctx = EvalContext::default();
    assert_eq!(
        evaluate(&rules, &ctx, &seen(0.9)).decision(),
        Decision::Block
    );
    assert_eq!(
        evaluate(&rules, &ctx, &seen(0.5)).decision(),
        Decision::Allow
    );
}

#[test]
fn an_exception_beats_the_select() {
    let mut social = flow(
        "social",
        vec![selector(APPS, "app", "com.x")],
        vec![step(1, block())],
    );
    social.exceptions = vec![selector(WEB, "host", "reddit.com")];
    let rules = bundle(vec![social]);
    let open = |selectors: Vec<SelectorRef>| {
        evaluate(&rules, &EvalContext::default(), &hit(selectors)).decision()
    };
    assert_eq!(open(vec![selector(APPS, "app", "com.x")]), Decision::Block);
    assert_eq!(
        open(vec![
            selector(APPS, "app", "com.x"),
            selector(WEB, "host", "old.reddit.com")
        ]),
        Decision::Allow
    );
}

#[test]
fn either_listed_app_matches() {
    let either = flow(
        "either",
        vec![
            selector(APPS, "app", "com.a"),
            selector(APPS, "app", "com.b"),
        ],
        vec![step(1, block())],
    );
    let rules = bundle(vec![either]);
    let open = |app: &str| {
        evaluate(
            &rules,
            &EvalContext::default(),
            &hit(vec![selector(APPS, "app", app)]),
        )
        .decision()
    };
    assert_eq!(open("com.a"), Decision::Block);
    assert_eq!(open("com.b"), Decision::Block);
    assert_eq!(open("com.c"), Decision::Allow);
}

#[test]
fn a_disabled_flow_does_not_block() {
    let mut rule = flow(
        "off",
        vec![selector(APPS, "app", "com.x")],
        vec![step(1, block())],
    );
    rule.enabled = false;
    let verdict = evaluate(
        &bundle(vec![rule]),
        &EvalContext::default(),
        &hit(vec![selector(APPS, "app", "com.x")]),
    );
    assert_eq!(verdict.decision(), Decision::Allow);
}

#[test]
fn compiled_index_matches_prefix_ignore_case_and_the_direct_path() {
    let names = "lockin.builtin.names";
    let rules = PolicyBundle {
        flows: vec![
            flow(
                "path",
                vec![selector("lockin.test.paths", "path", "/r/")],
                vec![step(1, block())],
            ),
            flow(
                "name",
                vec![selector(names, "name", "Reddit")],
                vec![step(1, block())],
            ),
        ],
        extensions: vec![
            InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: "lockin.test.paths".into(),
                    selectors: vec![SelectorSpec {
                        kind: "path".into(),
                        r#match: SelectorMatch::Prefix.into(),
                        ..SelectorSpec::default()
                    }],
                    ..ExtensionManifest::default()
                }),
                ..InstalledExtension::default()
            },
            InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: names.into(),
                    selectors: vec![SelectorSpec {
                        kind: "name".into(),
                        r#match: SelectorMatch::ExactIgnoreCase.into(),
                        ..SelectorSpec::default()
                    }],
                    ..ExtensionManifest::default()
                }),
                ..InstalledExtension::default()
            },
        ],
        ..PolicyBundle::default()
    };
    let compiled = CompiledBundle::compile(rules.clone());
    let ctx = EvalContext::default();
    let check = |selectors: Vec<SelectorRef>| {
        let event = hit(selectors);
        let direct = evaluate(&rules, &ctx, &event);
        let indexed = compiled.evaluate(&ctx, &event);
        assert_eq!(direct, indexed);
        direct
    };
    assert_eq!(
        check(vec![selector("lockin.test.paths", "path", "/r/all")]).flow_id,
        "path"
    );
    assert_eq!(
        check(vec![selector("lockin.test.paths", "path", "/other")]).decision(),
        Decision::Allow
    );
    assert_eq!(
        check(vec![selector(names, "name", "reddit")]).flow_id,
        "name"
    );
    assert_eq!(
        check(vec![selector(names, "name", "red")]).decision(),
        Decision::Allow
    );
}
