//! Host policy cases for night, quota, clock edges, and sensor failure. No device.
//!
//! `just harness check` runs these through `CompiledBundle::evaluate`. The bundle is still
//! a plan or a flow list when it is compiled. The enforcer receives time in the context.

mod night;
mod period;
mod sensor_fixture;
mod sensors;

use std::time::{SystemTime, UNIX_EPOCH};

use lockin_proto::commitment::v1::{AndroidProtections, Commitment, CommitmentLevel, Protections};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, Decision, EvalContext, Event, SelectorHit, Verdict, WarnAction,
    event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::model::Vector;

const MONDAY_MS: i64 = 1_704_067_200_000;
pub(super) const MINUTE_MS: i64 = 60_000;
pub(super) const DAY_MS: u64 = 86_400_000;
const APPS: &str = "lockin.builtin.apps";
pub(super) const APP: &str = "com.x";

const HOST_IDS: &[&str] = &[
    "night-window",
    "night-pass",
    "quota",
    "clock-boundary",
    "date-time",
    "offline-sensors",
];

pub(crate) struct PolicyLine {
    pub id: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// One line per case. A mismatch is a failed harness check.
#[must_use]
pub(crate) fn policy_lines() -> Vec<PolicyLine> {
    vec![
        night::night_window(),
        night::night_pass(),
        period::quota(),
        period::clock_boundary(),
        period::date_time(),
        sensors::offline_sensors(),
    ]
}

/// Prints the host policy cases. True when a verdict is wrong.
#[must_use]
pub(crate) fn policy_failed() -> bool {
    let lines = policy_lines();
    println!("policy");
    let drifted = lines.len() != HOST_IDS.len()
        || lines.iter().zip(HOST_IDS).any(|(line, id)| line.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for line in &lines {
        let state = if line.ok { "ok" } else { "mismatch" };
        if !line.ok {
            failed = true;
        }
        println!("  {:<16} {state}", line.id);
        if !line.ok {
            for row in line.detail.lines() {
                println!("    {row}");
            }
        }
    }
    failed
}

/// True when `id` is a host policy case. It does not need a device scenario.
#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    HOST_IDS.contains(&id)
}

/// Covered vectors for the host cases. Device scenarios are not required.
#[must_use]
pub(crate) fn registry_problems(vectors: &[Vector]) -> Vec<String> {
    HOST_IDS
        .iter()
        .filter_map(|id| vector_problem(vectors, id))
        .collect()
}

fn vector_problem(vectors: &[Vector], id: &str) -> Option<String> {
    let Some(vector) = vectors.iter().find(|vector| vector.id == id) else {
        return Some(format!("policy host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!("vector {id} is not a covered host policy scenario"))
    }
}

pub(super) fn want(
    misses: &mut Vec<String>,
    label: &str,
    verdict: &Verdict,
    decision: Decision,
    flow: &str,
) {
    if verdict.decision() == decision && verdict.flow_id == flow {
        return;
    }
    misses.push(format!(
        "{label}: decision {} flow {}, expected {} flow {}",
        decision_name(verdict.decision()),
        shown(&verdict.flow_id),
        decision_name(decision),
        shown(flow),
    ));
}

pub(super) fn line(id: &'static str, misses: &[String]) -> PolicyLine {
    PolicyLine {
        id,
        ok: misses.is_empty(),
        detail: misses.join("\n"),
    }
}

pub(super) fn rules(flows: Vec<lockin_proto::policy::v1::Flow>) -> PolicyBundle {
    PolicyBundle {
        flows,
        ..PolicyBundle::default()
    }
}

pub(super) fn lock_clock(mut bundle: PolicyBundle) -> PolicyBundle {
    bundle.commitment = Some(Commitment {
        active_level_id: "high".into(),
        levels: vec![CommitmentLevel {
            id: "high".into(),
            protections: Some(Protections {
                android: Some(AndroidProtections {
                    lock_date_time: true,
                    ..AndroidProtections::default()
                }),
                ..Protections::default()
            }),
            ..CommitmentLevel::default()
        }],
        ..Commitment::default()
    });
    bundle
}

pub(super) fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

pub(super) fn context(now_unix_ms: i64) -> EvalContext {
    EvalContext {
        now_unix_ms,
        ..EvalContext::default()
    }
}

pub(super) fn jumped(
    wall_day: i64,
    wall_minute: i64,
    trusted_day: i64,
    trusted_minute: i64,
) -> EvalContext {
    EvalContext {
        now_unix_ms: at(wall_day, wall_minute),
        trusted_unix_ms: at(trusted_day, trusted_minute),
        ..EvalContext::default()
    }
}

pub(super) fn hit_event(key: &str, at_unix_ms: i64) -> Event {
    Event {
        at_unix_ms,
        kind: Some(event::Kind::Hit(hit(key))),
        ..Event::default()
    }
}

pub(super) fn clock_event(key: &str, at_unix_ms: i64) -> Event {
    Event {
        at_unix_ms,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "edge".into(),
            foreground: Some(hit(key)),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    }
}

pub(super) fn empty_clock(at_unix_ms: i64) -> Event {
    Event {
        at_unix_ms,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "edge".into(),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    }
}

pub(super) fn block_action() -> response_step::Action {
    response_step::Action::Block(BlockAction::default())
}

pub(super) fn warn_action() -> response_step::Action {
    response_step::Action::Warn(WarnAction {})
}

pub(super) fn at(day: i64, minute: i64) -> i64 {
    MONDAY_MS + (day * 1_440 + minute) * MINUTE_MS
}

pub(super) fn wall_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

fn hit(key: &str) -> SelectorHit {
    SelectorHit {
        selectors: vec![app(key)],
        app_id: key.into(),
        ..SelectorHit::default()
    }
}

fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Friction => "friction",
        Decision::Block => "block",
        Decision::Unspecified => "unspecified",
    }
}

fn shown(flow: &str) -> &str {
    if flow.is_empty() { "-" } else { flow }
}

#[cfg(test)]
mod tests {
    use super::policy_lines;

    #[test]
    fn host_policy_cases_match() {
        let lines = policy_lines();
        assert_eq!(
            lines
                .iter()
                .map(|line| line.id)
                .collect::<Vec<_>>()
                .as_slice(),
            super::HOST_IDS
        );
        let failed: Vec<_> = lines
            .iter()
            .filter(|line| !line.ok)
            .map(|line| format!("{}: {}", line.id, line.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }
}
