//! Host alarm cases run by `just harness check`.
//!
//! Each case evaluates the stop gate and asserts the `AlarmDecision` from `decide`.
//! There is no device.

mod cases;

use lockin_policy::{condition_met, decide, quiet_match, require_unmet};
use lockin_proto::alarm::v1::{AlarmDecision, AlarmOutcome, AlarmPlan, AlarmRing, AlarmState};
use lockin_proto::common::v1::{Value, WeeklyWindow, value};
use lockin_proto::extension::v1::SignalValue;
use lockin_proto::policy::v1::{EvalContext, Gate, SignalGate, gate};

use crate::model::Vector;

const MINUTE_MS: i64 = 60_000;
// 2024-01-01 00:00 UTC, a Monday.
const MONDAY: i64 = 1_704_067_200_000;
const INTERVAL: i64 = 5 * MINUTE_MS;

const HOST_IDS: &[&str] = &[
    "alarm-fire",
    "alarm-wait",
    "alarm-silent",
    "alarm-stop",
    "alarm-dismiss",
    "alarm-unset-stop",
    "alarm-independent",
];

struct Row {
    id: &'static str,
    line: String,
    ok: bool,
    detail: String,
}

struct Want {
    outcome: AlarmOutcome,
    next_fire_unix_ms: i64,
    armed: bool,
    last_fired_unix_ms: i64,
    ring: bool,
    plan_id: &'static str,
}

/// Runs the host alarm cases and prints one line each.
///
/// A mismatch fails the check.
#[must_use]
pub(crate) fn alarm_failed() -> bool {
    let ran = rows();
    println!("alarm");
    let drifted =
        ran.len() != HOST_IDS.len() || ran.iter().zip(HOST_IDS).any(|(row, id)| row.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for row in &ran {
        let mark = if row.ok { "ok" } else { "mismatch" };
        if !row.ok {
            failed = true;
        }
        println!("  {:<20} {}  {mark}", row.id, row.line);
        if !row.ok {
            println!("    {}", row.detail);
        }
    }
    failed
}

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
        return Some(format!("alarm host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!("vector {id} is not a covered host alarm scenario"))
    }
}

fn rows() -> Vec<Row> {
    vec![
        cases::fire(),
        cases::wait_row(),
        cases::silent(),
        cases::stop(),
        cases::dismiss(),
        cases::unset_stop(),
        cases::independent(),
    ]
}

fn show(decision: &AlarmDecision, id: &'static str, detail: String) -> Row {
    Row {
        id,
        line: format!(
            "{} next {}",
            outcome_name(decision.outcome()),
            decision.next_fire_unix_ms
        ),
        ok: detail.is_empty(),
        detail,
    }
}

fn want(
    outcome: AlarmOutcome,
    next_fire_unix_ms: i64,
    armed: bool,
    last_fired_unix_ms: i64,
    ring: bool,
    plan_id: &'static str,
) -> Want {
    Want {
        outcome,
        next_fire_unix_ms,
        armed,
        last_fired_unix_ms,
        ring,
        plan_id,
    }
}

fn diff(label: &str, decision: &AlarmDecision, want: &Want) -> Option<String> {
    let mut gaps = Vec::new();
    if decision.outcome() != want.outcome {
        gaps.push(format!(
            "{label} outcome {} != {}",
            outcome_name(decision.outcome()),
            outcome_name(want.outcome)
        ));
    }
    if decision.next_fire_unix_ms != want.next_fire_unix_ms {
        gaps.push(format!(
            "{label} next_fire_unix_ms {} != {}",
            decision.next_fire_unix_ms, want.next_fire_unix_ms
        ));
    }
    match decision.state.as_ref() {
        Some(state) => {
            if state.armed != want.armed {
                gaps.push(format!("{label} armed {} != {}", state.armed, want.armed));
            }
            if state.last_fired_unix_ms != want.last_fired_unix_ms {
                gaps.push(format!(
                    "{label} last_fired_unix_ms {} != {}",
                    state.last_fired_unix_ms, want.last_fired_unix_ms
                ));
            }
            if state.plan_id != want.plan_id {
                gaps.push(format!(
                    "{label} plan_id {} != {}",
                    state.plan_id, want.plan_id
                ));
            }
        }
        None => gaps.push(format!("{label} missing state")),
    }
    let rang = decision.ring.is_some();
    if rang != want.ring {
        gaps.push(format!("{label} ring present {rang} != {}", want.ring));
    }
    if gaps.is_empty() {
        None
    } else {
        Some(gaps.join("; "))
    }
}

fn ring_copied(label: &str, decision: &AlarmDecision, plan: &AlarmPlan) -> Option<String> {
    if decision.ring == plan.ring {
        None
    } else {
        Some(format!("{label} ring was not copied from the plan"))
    }
}

fn judge(plan: &AlarmPlan, now: i64, state: &AlarmState, ctx: &EvalContext) -> AlarmDecision {
    let task_open = require_unmet(plan, ctx, &[], &[]);
    let met = condition_met(plan, ctx, &[], &[])
        || plan
            .require
            .as_ref()
            .is_some_and(|gate| gate.kind.is_some())
            && !task_open;
    decide(
        plan,
        now,
        state,
        met,
        ctx.utc_offset_minutes,
        false,
        quiet_match(plan, ""),
    )
}

fn met(plan: &AlarmPlan, ctx: &EvalContext) -> bool {
    condition_met(plan, ctx, &[], &[])
}

fn alarm_plan(
    id: &str,
    interval_ms: i64,
    active_window: Option<WeeklyWindow>,
    stop: Option<Gate>,
) -> AlarmPlan {
    AlarmPlan {
        id: id.to_owned(),
        interval_ms,
        active_window,
        stop,
        ring: Some(AlarmRing {
            sound_id: "bell".to_owned(),
            title: "Still going".to_owned(),
            body: "The stop condition has not passed.".to_owned(),
            ..AlarmRing::default()
        }),
        ..AlarmPlan::default()
    }
}

fn armed(plan_id: &str, last_fired_unix_ms: i64) -> AlarmState {
    AlarmState {
        plan_id: plan_id.to_owned(),
        armed: true,
        last_fired_unix_ms,
        disarmed: false,
    }
}

fn mornings() -> WeeklyWindow {
    WeeklyWindow {
        days: Vec::new(),
        start_minute: 6 * 60,
        end_minute: 9 * 60,
        all_day: false,
    }
}

fn context(now: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    }
}

fn context_signal(now: i64, on: bool) -> EvalContext {
    EvalContext {
        signals: vec![signal(on)],
        ..context(now)
    }
}

fn signal(on: bool) -> SignalValue {
    SignalValue {
        extension_id: "example.tasks".to_owned(),
        signal_id: "done".to_owned(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(on)),
        }),
        ..SignalValue::default()
    }
}

fn signal_gate() -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "example.tasks".to_owned(),
            signal_id: "done".to_owned(),
            when_missing: false,
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn at_minute(day: i64, minute_of_day: i64) -> i64 {
    MONDAY + (day * 1_440 + minute_of_day) * MINUTE_MS
}

const fn outcome_name(outcome: AlarmOutcome) -> &'static str {
    match outcome {
        AlarmOutcome::Fire => "fire",
        AlarmOutcome::Wait => "wait",
        AlarmOutcome::Silent => "silent",
        AlarmOutcome::Stop => "stop",
        AlarmOutcome::Unspecified => "unspecified",
    }
}

#[cfg(test)]
mod tests {
    use super::{HOST_IDS, rows};

    #[test]
    fn host_cases_pass_and_keep_their_ids() {
        let ran = rows();
        assert_eq!(ran.iter().map(|row| row.id).collect::<Vec<_>>(), HOST_IDS);
        let failed: Vec<_> = ran
            .iter()
            .filter(|row| !row.ok)
            .map(|row| format!("{}: {}", row.id, row.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }
}
