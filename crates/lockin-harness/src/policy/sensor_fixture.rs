//! Bundles for the offline-sensors host case.

use lockin_proto::builtin::v1::AppsConfig;
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, FailMode, FlowGrant, Grant, GrantScope, NightPassGrant,
    Protections, Sensor, SensorFailure, grant_scope,
};
use lockin_proto::common::v1::{DayOfWeek, Value, WeeklyWindow, value};
use lockin_proto::detect::v1::{AppCatalog, AppCatalogEntry, Category, CategorySet};
use lockin_proto::extension::v1::SignalValue;
use lockin_proto::night::v1::{NightPlan, RampStep};
use lockin_proto::policy::v1::{Flow, Gate, ResponseLadder, ResponseStep, ScheduleGate, gate};
use lockin_proto::sync::v1::PolicyBundle;

use super::{MINUTE_MS, app, block_action};

const BLOCKED: &str = "com.instagram.android";
const SLOTS: &str = "com.slots.game";
const DIALER: &str = "com.android.dialer";
const ANKI: &str = "net.ankiweb";

pub(super) fn sensor_bundle() -> PolicyBundle {
    PolicyBundle {
        flows: vec![
            block_on("app-block", BLOCKED, None),
            block_on(
                "gambling",
                "",
                Some(lockin_proto::extension::v1::SelectorRef {
                    extension_id: lockin_policy::DETECT_EXTENSION_ID.into(),
                    kind: "category".into(),
                    key: "gambling".into(),
                    ..lockin_proto::extension::v1::SelectorRef::default()
                }),
            ),
            evening_flow(),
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
        commitment: Some(day_commitment()),
        ..PolicyBundle::default()
    }
}

pub(super) fn locked_bundle() -> PolicyBundle {
    let mut bundle = sensor_bundle();
    let commitment = bundle.commitment.get_or_insert_with(Commitment::default);
    commitment.active_level_id = "locked".into();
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
    bundle
}

fn day_commitment() -> Commitment {
    Commitment {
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
    }
}

fn block_on(
    id: &str,
    app_key: &str,
    selector: Option<lockin_proto::extension::v1::SelectorRef>,
) -> Flow {
    let selects = match selector {
        Some(selector) => vec![selector],
        None => vec![app(app_key)],
    };
    Flow {
        id: id.into(),
        enabled: true,
        selects,
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(block_action()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn evening_flow() -> Flow {
    Flow {
        id: "evening".into(),
        enabled: true,
        selects: vec![app("com.schedule")],
        gate: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    start_minute: 22 * 60,
                    end_minute: 23 * 60,
                    ..WeeklyWindow::default()
                }],
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(block_action()),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

pub(super) fn night_bundle() -> PolicyBundle {
    PolicyBundle {
        night_plans: vec![NightPlan {
            id: "sleep".into(),
            enabled: true,
            days: vec![DayOfWeek::Monday.into()],
            lights_out_minute: 22 * 60,
            wake_minute: 7 * 60,
            ramp: vec![RampStep {
                response: Some(ResponseStep {
                    from_attempt: 1,
                    action: Some(block_action()),
                    ..ResponseStep::default()
                }),
                ..RampStep::default()
            }],
            allowed: vec![app(ANKI)],
            ..NightPlan::default()
        }],
        ..PolicyBundle::default()
    }
}

pub(super) fn flow_grant(now: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::Flow(FlowGrant {
                flow_id: "app-block".into(),
            })),
        }),
        starts_at_unix_ms: now - MINUTE_MS,
        ends_at_unix_ms: now + MINUTE_MS,
        ..Grant::default()
    }
}

pub(super) fn night_grant(now: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
                night_plan_id: "sleep".into(),
            })),
        }),
        starts_at_unix_ms: now - MINUTE_MS,
        ends_at_unix_ms: now + 15 * MINUTE_MS,
        ..Grant::default()
    }
}

pub(super) fn network_down() -> SignalValue {
    SignalValue {
        extension_id: "lockin.builtin.network".into(),
        signal_id: "unreachable".into(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(true)),
        }),
        ..SignalValue::default()
    }
}
