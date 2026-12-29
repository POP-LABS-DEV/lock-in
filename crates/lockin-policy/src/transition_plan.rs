//! Gate facts for one transition step.
//!
//! Quota arithmetic stays in [`crate::gate::Gates::passes`]. This walk only adds
//! true / false / unknown for missing signals.

use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::policy::v1::{
    Diagnostic, Flow, Gate, MissingPolicy, ResponseStep, SignalGate, gate, response_step,
};

use crate::gate::Gates;

pub(super) const MINUTE_MS: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    True,
    False,
    Unknown,
}

pub(super) fn condition(flow: &Flow, gates: &Gates<'_>, trace: &mut Vec<Diagnostic>) -> Fact {
    let missing = flow.missing_input.as_ref();
    let policy = missing.map_or(
        MissingPolicy::Unspecified,
        lockin_proto::policy::v1::MissingInput::policy,
    );
    let max_age_ms = missing.map_or(0, |item| item.max_age_ms);
    walk(
        flow.gate.as_ref(),
        gates,
        &flow.selects,
        policy,
        max_age_ms,
        trace,
    )
}

pub(super) fn pick_step<'a>(
    flow: &'a Flow,
    count: i32,
    gates: &Gates<'_>,
) -> Option<&'a ResponseStep> {
    let steps = flow.respond.as_ref()?.steps.as_slice();
    if steps.is_empty() {
        return None;
    }
    steps
        .iter()
        .rev()
        .find(|step| step.from_attempt <= count && gates.passes(step.gate.as_ref(), &flow.selects))
}

pub(super) fn block_step(flow: &Flow) -> Option<&ResponseStep> {
    flow.respond
        .as_ref()?
        .steps
        .iter()
        .find(|step| matches!(step.action.as_ref(), Some(response_step::Action::Block(_))))
}

pub(super) fn next_boundary(
    now: i64,
    offset_minutes: i32,
    day_starts_minute: i32,
    windows: &[WeeklyWindow],
) -> Option<i64> {
    let mut best: Option<i64> = None;
    for window in windows {
        if crate::gate::is_all_day_window(window) {
            consider(
                &mut best,
                next_minute(now, offset_minutes, day_starts_minute),
                now,
            );
            continue;
        }
        consider(
            &mut best,
            next_minute(now, offset_minutes, window.start_minute),
            now,
        );
        consider(
            &mut best,
            next_minute(now, offset_minutes, window.end_minute),
            now,
        );
    }
    best
}

pub(super) fn schedule_windows(gate: &Gate, out: &mut Vec<WeeklyWindow>) {
    match gate.kind.as_ref() {
        Some(gate::Kind::Schedule(schedule)) => out.extend(schedule.windows.iter().cloned()),
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            for child in &list.gates {
                schedule_windows(child, out);
            }
        }
        Some(gate::Kind::Negate(inner)) => schedule_windows(inner, out),
        _ => {}
    }
}

fn walk(
    gate: Option<&Gate>,
    gates: &Gates<'_>,
    own: &[lockin_proto::extension::v1::SelectorRef],
    policy: MissingPolicy,
    max_age_ms: i64,
    trace: &mut Vec<Diagnostic>,
) -> Fact {
    let Some(gate) = gate else {
        return Fact::True;
    };
    match gate.kind.as_ref() {
        None => Fact::True,
        Some(gate::Kind::All(list)) => {
            let mut unknown = false;
            for child in &list.gates {
                match walk(Some(child), gates, own, policy, max_age_ms, trace) {
                    Fact::False => return Fact::False,
                    Fact::Unknown => unknown = true,
                    Fact::True => {}
                }
            }
            if unknown { Fact::Unknown } else { Fact::True }
        }
        Some(gate::Kind::Any(list)) => {
            let mut unknown = false;
            for child in &list.gates {
                match walk(Some(child), gates, own, policy, max_age_ms, trace) {
                    Fact::True => return Fact::True,
                    Fact::Unknown => unknown = true,
                    Fact::False => {}
                }
            }
            if unknown { Fact::Unknown } else { Fact::False }
        }
        Some(gate::Kind::Negate(inner)) => {
            match walk(Some(inner), gates, own, policy, max_age_ms, trace) {
                Fact::True => Fact::False,
                Fact::False => Fact::True,
                Fact::Unknown => Fact::Unknown,
            }
        }
        Some(gate::Kind::Signal(signal)) => {
            signal_fact(signal, gates, own, policy, max_age_ms, trace)
        }
        Some(_) => {
            if gates.passes(Some(gate), own) {
                Fact::True
            } else {
                Fact::False
            }
        }
    }
}

fn signal_fact(
    signal: &SignalGate,
    gates: &Gates<'_>,
    own: &[lockin_proto::extension::v1::SelectorRef],
    policy: MissingPolicy,
    max_age_ms: i64,
    trace: &mut Vec<Diagnostic>,
) -> Fact {
    let now = gates.ctx.now_unix_ms;
    let fresh = gates.ctx.signals.iter().any(|value| {
        value.extension_id == signal.extension_id
            && value.signal_id == signal.signal_id
            && value.key == signal.key
            && value.value.is_some()
            && (value.expires_at_unix_ms == 0 || value.expires_at_unix_ms > now)
    });
    if fresh {
        return passed(gates.passes(Some(&signal_gate(signal)), own));
    }
    match policy {
        // Legacy `when_missing`. This is not HOLD_AFFECTED.
        MissingPolicy::Unspecified => passed(signal.when_missing),
        MissingPolicy::HoldAffected => Fact::Unknown,
        MissingPolicy::SkipAndReport => {
            trace.push(note("missing_input", "skip_and_report"));
            Fact::False
        }
        MissingPolicy::LastTrusted => trusted_signal(signal, gates, own, max_age_ms, trace),
    }
}

fn trusted_signal(
    signal: &SignalGate,
    gates: &Gates<'_>,
    own: &[lockin_proto::extension::v1::SelectorRef],
    max_age_ms: i64,
    trace: &mut Vec<Diagnostic>,
) -> Fact {
    let now = gates.ctx.now_unix_ms;
    let fresh_enough = max_age_ms > 0
        && gates.ctx.signals.iter().any(|value| {
            value.extension_id == signal.extension_id
                && value.signal_id == signal.signal_id
                && value.key == signal.key
                && value.value.is_some()
                && now.saturating_sub(value.observed_at_unix_ms) <= max_age_ms
        });
    if !fresh_enough {
        trace.push(note("missing_input", "last_trusted"));
        return Fact::Unknown;
    }
    let mut ctx = gates.ctx.clone();
    for value in &mut ctx.signals {
        if value.extension_id == signal.extension_id
            && value.signal_id == signal.signal_id
            && value.key == signal.key
        {
            value.expires_at_unix_ms = 0;
        }
    }
    let trusted = Gates {
        ctx: &ctx,
        matcher: gates.matcher,
        profiles: gates.profiles,
    };
    passed(trusted.passes(Some(&signal_gate(signal)), own))
}

fn signal_gate(signal: &SignalGate) -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(signal.clone())),
        ..Gate::default()
    }
}

fn passed(yes: bool) -> Fact {
    if yes { Fact::True } else { Fact::False }
}

fn consider(best: &mut Option<i64>, at: i64, now: i64) {
    if at > now {
        *best = Some(best.map_or(at, |have| have.min(at)));
    }
}

fn next_minute(now: i64, offset_minutes: i32, edge_minute: i32) -> i64 {
    let local = now.div_euclid(MINUTE_MS) + i64::from(offset_minutes);
    let minute = local.rem_euclid(1440);
    let mut delta = i64::from(edge_minute) - minute;
    if delta <= 0 {
        delta += 1440;
    }
    now + delta * MINUTE_MS
}

pub(super) fn note(code: &str, detail: &str) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        detail: detail.to_owned(),
        ..Diagnostic::default()
    }
}
