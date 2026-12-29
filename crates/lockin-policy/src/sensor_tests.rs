use prost::Message;

use lockin_proto::browser::v1::ExtensionSupport;
use lockin_proto::builtin::v1::{AppsConfig, SurfaceDefinition, SurfacesConfig};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, FailMode, Protections, Sensor, SensorFailure, SensorOutage,
};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::detect::v1::{AppCatalog, AppCatalogEntry, Category, CategorySet};
use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension, SelectorRef};
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, Gate, HitSource, QuotaDirection, QuotaGate,
    QuotaMetric, QuotaWindow, ResponseLadder, ResponseStep, ScheduleGate, SelectorHit, Verdict,
    event, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use super::{DETECT_EXTENSION_ID, evaluate};

const NOW: i64 = 1_704_067_200_000 + 12 * 60 * 60_000;
const ALLOWED: &str = "com.allowed";
const BLOCKED: &str = "com.instagram.android";
const SLOTS: &str = "com.slots.game";
const DIALER: &str = "com.android.dialer";
const CHROME: &str = "com.android.chrome";
const NOTES: &str = "com.notes";
const VIDEO: &str = "com.video";

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn category(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: DETECT_EXTENSION_ID.into(),
        kind: "category".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn block_flow(id: &str, selects: Vec<SelectorRef>) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects,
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

fn extension(id: &str, config: &impl Message) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.into(),
            ..ExtensionManifest::default()
        }),
        config: config.encode_to_vec(),
        ..InstalledExtension::default()
    }
}

fn bundle() -> PolicyBundle {
    PolicyBundle {
        flows: vec![
            block_flow("app-block", vec![app(BLOCKED)]),
            block_flow("gambling", vec![category("gambling")]),
        ],
        apps: Some(AppsConfig {
            essential_app_ids: vec![DIALER.into()],
            ..AppsConfig::default()
        }),
        categories: Some(CategorySet {
            categories: vec![Category {
                id: "gambling".into(),
                confirm_model_id: "slots-model".into(),
                ..Category::default()
            }],
            ..CategorySet::default()
        }),
        app_catalog: Some(AppCatalog {
            entries: vec![AppCatalogEntry {
                app_id: SLOTS.into(),
                category_ids: vec!["gambling".into()],
                ..AppCatalogEntry::default()
            }],
            ..AppCatalog::default()
        }),
        commitment: Some(Commitment {
            active_level_id: "day".into(),
            levels: vec![CommitmentLevel {
                id: "day".into(),
                rank: 1,
                protections: Some(Protections {
                    failures: vec![SensorFailure {
                        sensor: Sensor::Accessibility.into(),
                        grace_seconds: 30,
                        ..SensorFailure::default()
                    }],
                    ..Protections::default()
                }),
                ..CommitmentLevel::default()
            }],
            ..Commitment::default()
        }),
        ..PolicyBundle::default()
    }
}

fn outage(sensor: Sensor, since_unix_ms: i64, subject: &str) -> SensorOutage {
    SensorOutage {
        sensor: sensor.into(),
        since_unix_ms,
        subject: subject.into(),
    }
}

fn context(outages: Vec<SensorOutage>) -> EvalContext {
    EvalContext {
        now_unix_ms: NOW,
        sensor_outages: outages,
        ..EvalContext::default()
    }
}

fn hit(key: &str) -> Event {
    Event {
        at_unix_ms: NOW,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app(key)],
            app_id: key.into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn judge(bundle: &PolicyBundle, ctx: &EvalContext, key: &str) -> Verdict {
    evaluate(bundle, ctx, &hit(key))
}

fn headline(verdict: &Verdict) -> &str {
    verdict
        .explanation
        .as_ref()
        .map_or("", |explanation| explanation.headline.as_str())
}

#[test]
fn accessibility_blocks_a_normal_app_and_leaves_essentials() {
    let bundle = bundle();
    let down = context(vec![outage(Sensor::Accessibility, NOW - 31_000, "")]);
    let allowed = judge(&bundle, &down, ALLOWED);
    let dialer = judge(&bundle, &down, DIALER);
    let instagram = judge(&bundle, &down, BLOCKED);

    assert_eq!(allowed.decision(), Decision::Block);
    assert_eq!(allowed.flow_id, "");
    assert_eq!(headline(&allowed), "Accessibility is off");
    assert_eq!(dialer.decision(), Decision::Allow);
    assert_eq!(instagram.decision(), Decision::Block);
    assert_eq!(instagram.flow_id, "app-block");
}

#[test]
fn a_rule_cannot_block_a_pinned_app_and_can_still_block_the_dialer() {
    let mut rules = bundle();
    rules
        .flows
        .push(block_flow("home-block", vec![app("com.android.launcher3")]));
    rules
        .flows
        .push(block_flow("dialer-block", vec![app(DIALER)]));
    rules.apps = Some(AppsConfig {
        essential_app_ids: vec![DIALER.into(), "com.android.launcher3".into()],
        pinned_open_app_ids: vec![
            "com.android.launcher3".into(),
            "dev.lockin.v2".into(),
            "com.google.android.apps.walletnfcrel".into(),
        ],
        ..AppsConfig::default()
    });
    let quiet = context(vec![]);
    assert_eq!(
        judge(&rules, &quiet, "com.android.launcher3").decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&rules, &quiet, "dev.lockin.v2").decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&rules, &quiet, "com.google.android.apps.walletnfcrel").decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &quiet, DIALER).decision(), Decision::Block);
}

#[test]
fn a_rule_cannot_block_a_pinned_bank_and_can_still_block_the_dialer() {
    let mut rules = bundle();
    rules.flows.push(block_flow(
        "bank-block",
        vec![app("com.rbc.mobile.android")],
    ));
    rules
        .flows
        .push(block_flow("dialer-block", vec![app(DIALER)]));
    rules.apps = Some(AppsConfig {
        essential_app_ids: vec![DIALER.into()],
        pinned_open_app_ids: vec!["com.rbc.mobile.android".into()],
        ..AppsConfig::default()
    });
    let quiet = context(vec![]);
    assert_eq!(
        judge(&rules, &quiet, "com.rbc.mobile.android").decision(),
        Decision::Allow
    );
    assert_eq!(judge(&rules, &quiet, DIALER).decision(), Decision::Block);

    let mut with_activity = hit("com.rbc.mobile.android");
    if let Some(event::Kind::Hit(hit)) = with_activity.kind.as_mut() {
        hit.selectors.push(SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "activity".into(),
            key: "com.rbc.mobile.android/.Main".into(),
            ..SelectorRef::default()
        });
    }
    assert_eq!(
        evaluate(&rules, &quiet, &with_activity).decision(),
        Decision::Allow
    );
}

#[test]
fn block_all_leaves_the_system_phone_open_and_an_empty_list_blocks_the_dialer() {
    let down = context(vec![outage(Sensor::Accessibility, NOW - 31_000, "")]);
    let open = block_all_with(vec!["com.android.phone".into()]);
    assert_eq!(
        judge(&open, &down, "com.android.phone").decision(),
        Decision::Allow
    );
    assert_eq!(
        judge(&open, &down, "com.android.settings").decision(),
        Decision::Block
    );

    let empty = block_all_with(vec![]);
    assert_eq!(judge(&empty, &down, DIALER).decision(), Decision::Block);
}

fn block_all_with(essentials: Vec<String>) -> PolicyBundle {
    let mut rules = bundle();
    rules.commitment.as_mut().expect("commitment").levels[0]
        .protections
        .as_mut()
        .expect("protections")
        .failures[0]
        .mode = FailMode::BlockAll.into();
    rules.apps = Some(AppsConfig {
        essential_app_ids: essentials,
        ..AppsConfig::default()
    });
    rules
}

#[test]
fn accessibility_waits_out_its_grace_period() {
    let bundle = bundle();
    let fresh = context(vec![outage(Sensor::Accessibility, NOW - 5_000, "")]);
    let elapsed = context(vec![outage(Sensor::Accessibility, NOW - 31_000, "")]);

    assert_eq!(judge(&bundle, &fresh, ALLOWED).decision(), Decision::Allow);
    assert_eq!(
        judge(&bundle, &elapsed, ALLOWED).decision(),
        Decision::Block
    );
}

#[test]
fn screen_watch_blocks_only_pixel_targets() {
    let bundle = bundle();
    let down = context(vec![outage(Sensor::ScreenWatch, 0, "")]);
    let slots = judge(&bundle, &down, SLOTS);
    let allowed = judge(&bundle, &down, ALLOWED);

    assert_eq!(slots.decision(), Decision::Block);
    assert_eq!(headline(&slots), "Screen watch is off");
    assert_eq!(allowed.decision(), Decision::Allow);
    assert_eq!(
        judge(&bundle, &context(vec![]), SLOTS).decision(),
        Decision::Allow
    );
}

#[test]
fn a_closed_gate_is_not_a_pixel_target() {
    let mut rules = bundle();
    rules.flows[1].gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 22 * 60,
                end_minute: 23 * 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let down = context(vec![outage(Sensor::ScreenWatch, 0, "")]);

    assert_eq!(judge(&rules, &down, SLOTS).decision(), Decision::Allow);
}

#[test]
fn an_excepted_catalog_app_stays_open_when_screen_watch_is_down() {
    let mut rules = bundle();
    rules.flows[1].exceptions = vec![app(SLOTS)];
    let down = context(vec![outage(Sensor::ScreenWatch, 0, "")]);

    assert_eq!(judge(&rules, &down, SLOTS).decision(), Decision::Allow);
}

#[test]
fn a_pixel_surface_app_is_a_screen_watch_target() {
    let mut rules = bundle();
    rules.flows.push(block_flow(
        "player",
        vec![SelectorRef {
            extension_id: "lockin.builtin.surfaces".into(),
            kind: "surface".into(),
            key: "player".into(),
            ..SelectorRef::default()
        }],
    ));
    rules.extensions.push(extension(
        "lockin.builtin.surfaces",
        &SurfacesConfig {
            definitions: vec![SurfaceDefinition {
                id: "player".into(),
                app_id: VIDEO.into(),
                screen_category_id: "shorts".into(),
                ..SurfaceDefinition::default()
            }],
        },
    ));
    let down = context(vec![outage(Sensor::ScreenWatch, 0, "")]);

    assert_eq!(
        headline(&judge(&rules, &down, VIDEO)),
        "Screen watch is off"
    );
    assert_eq!(judge(&rules, &down, NOTES).decision(), Decision::Allow);
}

#[test]
fn detection_model_blocks_only_categories_that_use_it() {
    let bundle = bundle();
    let other = context(vec![outage(Sensor::DetectionModel, 0, "other-model")]);
    let slots_model = context(vec![outage(Sensor::DetectionModel, 0, "slots-model")]);
    let failed = judge(&bundle, &slots_model, SLOTS);

    assert_eq!(judge(&bundle, &other, SLOTS).decision(), Decision::Allow);
    assert_eq!(failed.decision(), Decision::Block);
    assert_eq!(headline(&failed), "Detection model is off");
    assert_eq!(
        judge(&bundle, &slots_model, ALLOWED).decision(),
        Decision::Allow
    );
}

#[test]
fn browser_extension_blocks_the_named_browser() {
    let bundle = bundle();
    let chrome = context(vec![outage(Sensor::BrowserExtension, 0, CHROME)]);

    assert_eq!(
        headline(&judge(&bundle, &chrome, CHROME)),
        "Browser extension is off"
    );
    assert_eq!(judge(&bundle, &chrome, NOTES).decision(), Decision::Allow);
}

#[test]
fn a_missing_browser_subject_blocks_extension_browsers_from_the_catalog() {
    let mut rules = bundle();
    rules.browsers = Some(lockin_proto::browser::v1::BrowserCatalog {
        entries: vec![lockin_proto::browser::v1::BrowserEntry {
            app_ids: vec![CHROME.into()],
            support: ExtensionSupport::Full.into(),
            ..lockin_proto::browser::v1::BrowserEntry::default()
        }],
        ..lockin_proto::browser::v1::BrowserCatalog::default()
    });
    let down = context(vec![outage(Sensor::BrowserExtension, 0, "")]);

    assert_eq!(judge(&rules, &down, CHROME).decision(), Decision::Block);
    assert_eq!(judge(&rules, &down, NOTES).decision(), Decision::Allow);
}

#[test]
fn vpn_reports_and_does_not_block() {
    let bundle = bundle();
    let down = context(vec![outage(Sensor::Vpn, 0, "")]);
    let allowed = judge(&bundle, &down, ALLOWED);
    let instagram = judge(&bundle, &down, BLOCKED);

    assert_eq!(allowed.decision(), Decision::Allow);
    assert_eq!(headline(&allowed), "");
    assert_eq!(instagram.flow_id, "app-block");
}

#[test]
fn clock_blocks_every_non_essential() {
    let bundle = bundle();
    let down = context(vec![outage(Sensor::Clock, 0, "")]);

    assert_eq!(headline(&judge(&bundle, &down, ALLOWED)), "Clock is off");
    assert_eq!(judge(&bundle, &down, DIALER).decision(), Decision::Allow);
}

#[test]
fn an_explicit_report_replaces_the_accessibility_suggestion() {
    let mut rules = bundle();
    let level = &mut rules.commitment.as_mut().expect("commitment").levels[0];
    level.protections.as_mut().expect("protections").failures[0].mode = FailMode::Report.into();
    let down = context(vec![outage(Sensor::Accessibility, 0, "")]);

    assert_eq!(judge(&rules, &down, ALLOWED).decision(), Decision::Allow);
}

#[test]
fn a_higher_level_can_block_all_for_screen_watch() {
    let mut rules = bundle();
    let commitment = rules.commitment.as_mut().expect("commitment");
    commitment.levels.push(CommitmentLevel {
        id: "locked".into(),
        rank: 5,
        protections: Some(Protections {
            failures: vec![SensorFailure {
                sensor: Sensor::ScreenWatch.into(),
                mode: FailMode::BlockAll.into(),
                ..SensorFailure::default()
            }],
            ..Protections::default()
        }),
        ..CommitmentLevel::default()
    });
    commitment.active_level_id = "locked".into();
    let down = context(vec![outage(Sensor::ScreenWatch, 0, "")]);

    assert_eq!(
        headline(&judge(&rules, &down, ALLOWED)),
        "Screen watch is off"
    );
    assert_eq!(judge(&rules, &down, DIALER).decision(), Decision::Allow);
}

#[test]
fn offline_matches_the_online_verdict_and_is_not_a_sensor_block() {
    let bundle = bundle();
    let online = EvalContext {
        now_unix_ms: NOW,
        ..EvalContext::default()
    };
    let mut offline = online.clone();
    offline.offline = true;
    offline
        .signals
        .push(lockin_proto::extension::v1::SignalValue {
            extension_id: "lockin.builtin.network".into(),
            signal_id: "unreachable".into(),
            value: Some(lockin_proto::common::v1::Value {
                kind: Some(lockin_proto::common::v1::value::Kind::BoolValue(true)),
            }),
            ..lockin_proto::extension::v1::SignalValue::default()
        });

    assert_eq!(
        judge(&bundle, &online, ALLOWED),
        judge(&bundle, &offline, ALLOWED)
    );
    assert_eq!(
        judge(&bundle, &online, BLOCKED),
        judge(&bundle, &offline, BLOCKED)
    );
    assert_eq!(
        judge(&bundle, &offline, ALLOWED).decision(),
        Decision::Allow
    );
    assert_eq!(judge(&bundle, &offline, BLOCKED).flow_id, "app-block");
    assert_eq!(headline(&judge(&bundle, &offline, BLOCKED)), "");
}

#[test]
fn a_browser_hit_with_no_subject_is_a_browser_dependent() {
    let bundle = bundle();
    let down = context(vec![outage(Sensor::BrowserExtension, 0, "")]);
    let event = Event {
        at_unix_ms: NOW,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: NOTES.into(),
            source: HitSource::Browser.into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };

    assert_eq!(
        headline(&evaluate(&bundle, &down, &event)),
        "Browser extension is off"
    );
}

#[test]
fn notification_listener_reports_unless_the_level_says_otherwise() {
    let bundle = bundle();
    let suggested = context(vec![outage(Sensor::NotificationListener, 0, "")]);
    let event = Event {
        at_unix_ms: NOW,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: ALLOWED.into(),
            source: HitSource::Notification.into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };

    assert_eq!(
        evaluate(&bundle, &suggested, &event).decision(),
        Decision::Allow
    );
}

#[test]
fn quota_still_blocks_while_offline() {
    let rules = PolicyBundle {
        flows: vec![Flow {
            id: "opens".into(),
            enabled: true,
            selects: vec![app(ALLOWED)],
            gate: Some(Gate {
                kind: Some(gate::Kind::Quota(QuotaGate {
                    metric: QuotaMetric::Opens.into(),
                    window: QuotaWindow::Day.into(),
                    limit: 2,
                    direction: QuotaDirection::Reached.into(),
                    ..QuotaGate::default()
                })),
                ..Gate::default()
            }),
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    let mut offline = EvalContext {
        now_unix_ms: NOW,
        offline: true,
        usage: vec![lockin_proto::policy::v1::UsageCounter {
            selector: Some(app(ALLOWED)),
            opens_day: 2,
            ..lockin_proto::policy::v1::UsageCounter::default()
        }],
        ..EvalContext::default()
    };
    assert_eq!(judge(&rules, &offline, ALLOWED).flow_id, "opens");
    offline.usage[0].opens_day = 1;
    assert_eq!(judge(&rules, &offline, ALLOWED).decision(), Decision::Allow);
}
