//! `lower_hypothetical_use` walks each stretch one cut at a time.
//!
//! From the stretch start, take the earliest following cut, append one
//! [`LoweredPoint`], advance virtual time to that cut, and repeat until the
//! stretch end. [`UsageCut::End`] is last.

use lockin_proto::activity::v1::UsageSample;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    ClockBoundary, CompiledPolicy, CooldownGate, EvalContext, Event, Flow, Gate, HitSource,
    Lockout, LoweredPoint, QuotaGate, SelectorHit, SimulationRequest, Transition, UsageCounter,
    UsageCut, event, gate, response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use crate::gate::{ContinuousUse, Gates};
use crate::select::Matcher;
use crate::transition::{Snapshot, next_schedule_edge, transition};
use crate::usage::{SampleAt, fold_counters, next_usage_day_edge};

const MINUTE_MS: i64 = 60_000;
const APPS: &str = "lockin.builtin.apps";

pub(super) struct Walked {
    pub lowered: Vec<LoweredPoint>,
    pub transitions: Vec<Transition>,
}

pub(super) fn lower_hypothetical_use(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    prior: &RuntimeState,
    request: &SimulationRequest,
) -> Walked {
    let mut stretches = request.hypothetical_use.clone();
    stretches.retain(|item| item.minutes > 0 && !item.app_id.is_empty());
    stretches.sort_by_key(|item| item.start_unix_ms);
    let mut walked = Walked {
        lowered: Vec::new(),
        transitions: Vec::new(),
    };
    if stretches.is_empty() {
        return walked;
    }
    let offset = request
        .initial_usage
        .as_ref()
        .map_or(0, |fork| fork.utc_offset_minutes);
    let day_starts = request
        .initial_usage
        .as_ref()
        .map_or(0, |fork| fork.day_starts_minute);
    let mut runtime = prior.clone();
    let mut continuous = ContinuousUse::default();
    if let Some(fork) = request.initial_usage.as_ref()
        && fork.session_minutes > 0
    {
        let first = &stretches[0];
        let back = first
            .start_unix_ms
            .saturating_sub(i64::from(fork.session_minutes).saturating_mul(MINUTE_MS));
        note_at(
            &mut continuous,
            back,
            &first.app_id,
            offset,
            day_starts,
            &runtime,
        );
    }
    for stretch in &stretches {
        let start = stretch.start_unix_ms;
        let end = start.saturating_add(i64::from(stretch.minutes).saturating_mul(MINUTE_MS));
        let app = stretch.app_id.as_str();
        emit(
            bundle,
            compiled,
            request,
            &mut walked,
            &mut runtime,
            &mut continuous,
            start,
            app,
            UsageCut::Start,
            false,
            offset,
            day_starts,
        );
        let mut now = start;
        loop {
            let cuts = following_cuts(
                bundle,
                request,
                &runtime,
                &continuous,
                app,
                now,
                end,
                offset,
                day_starts,
            );
            let Some(soonest) = cuts.iter().map(|cut| cut.at).min() else {
                break;
            };
            for cut in cuts.iter().filter(|cut| cut.at == soonest) {
                emit(
                    bundle,
                    compiled,
                    request,
                    &mut walked,
                    &mut runtime,
                    &mut continuous,
                    cut.at,
                    app,
                    cut.kind,
                    cut.clock,
                    offset,
                    day_starts,
                );
            }
            now = soonest;
            if now >= end {
                break;
            }
        }
        if walked
            .lowered
            .last()
            .is_none_or(|point| point.cut() != UsageCut::End || point.at_unix_ms != end)
        {
            emit(
                bundle,
                compiled,
                request,
                &mut walked,
                &mut runtime,
                &mut continuous,
                end,
                app,
                UsageCut::End,
                false,
                offset,
                day_starts,
            );
        }
    }
    walked
}

struct Cut {
    at: i64,
    kind: UsageCut,
    clock: bool,
}

fn following_cuts(
    bundle: &PolicyBundle,
    request: &SimulationRequest,
    runtime: &RuntimeState,
    continuous: &ContinuousUse,
    app: &str,
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
) -> Vec<Cut> {
    let mut found = Vec::new();
    if let Some(at) = next_quota(bundle, request, now, end, offset, day_starts) {
        found.push(Cut {
            at,
            kind: UsageCut::Quota,
            clock: false,
        });
    }
    if let Some(at) = next_cooldown(
        bundle, continuous, runtime, app, now, end, offset, day_starts,
    ) {
        found.push(Cut {
            at,
            kind: UsageCut::Cooldown,
            clock: false,
        });
    }
    if let Some(at) = next_schedule_edge(bundle, now, offset)
        && at > now
        && at <= end
    {
        found.push(Cut {
            at,
            kind: UsageCut::Schedule,
            clock: true,
        });
    }
    if let Some(at) = runtime
        .lockouts
        .iter()
        .map(|lockout| lockout.until_unix_ms)
        .filter(|at| *at > now && *at <= end)
        .min()
    {
        found.push(Cut {
            at,
            kind: UsageCut::Hold,
            clock: true,
        });
    }
    if let Some(at) = next_reset(bundle, runtime, now, end, offset, day_starts) {
        found.push(Cut {
            at,
            kind: UsageCut::Reset,
            clock: true,
        });
    }
    let Some(soonest) = found.iter().map(|cut| cut.at).min() else {
        return Vec::new();
    };
    let mut soon = found
        .into_iter()
        .filter(|cut| cut.at == soonest)
        .collect::<Vec<_>>();
    soon.sort_by_key(|cut| cut_rank(cut.kind));
    soon
}

fn cut_rank(kind: UsageCut) -> u8 {
    match kind {
        UsageCut::Reset => 0,
        UsageCut::Schedule => 1,
        UsageCut::Hold => 2,
        UsageCut::Cooldown => 3,
        UsageCut::Quota => 4,
        UsageCut::Start | UsageCut::End | UsageCut::Unspecified => 5,
    }
}

fn next_quota(
    bundle: &PolicyBundle,
    request: &SimulationRequest,
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
) -> Option<i64> {
    let baseline = quota_bits(bundle, request, now, offset, day_starts);
    if baseline.is_empty() {
        return None;
    }
    first_change(now, end, offset, day_starts, |at| {
        quota_bits(bundle, request, at, offset, day_starts) == baseline
    })
}

fn next_cooldown(
    bundle: &PolicyBundle,
    continuous: &ContinuousUse,
    runtime: &RuntimeState,
    app: &str,
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
) -> Option<i64> {
    let mut best: Option<i64> = None;
    for minutes in cooldown_minutes(bundle) {
        if session_at(
            bundle, continuous, now, now, app, offset, day_starts, runtime,
        ) >= minutes
        {
            continue;
        }
        let Some(at) = first_true(now, end, offset, day_starts, |at| {
            session_at(
                bundle, continuous, now, at, app, offset, day_starts, runtime,
            ) >= minutes
        }) else {
            continue;
        };
        best = Some(best.map_or(at, |have| have.min(at)));
    }
    best
}

fn next_reset(
    bundle: &PolicyBundle,
    runtime: &RuntimeState,
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
) -> Option<i64> {
    let mut best = day_reset(now, end, offset, day_starts);
    for flow in &bundle.flows {
        let Some(at) = ladder_restart(flow, runtime, now, end, offset, day_starts) else {
            continue;
        };
        best = Some(best.map_or(at, |have| have.min(at)));
    }
    best
}

fn day_reset(now: i64, end: i64, offset: i32, day_starts: i32) -> Option<i64> {
    let mut edge = next_usage_day_edge(now, offset, day_starts);
    while edge <= end {
        if edge > now {
            return Some(edge);
        }
        edge = next_usage_day_edge(edge, offset, day_starts);
    }
    None
}

/// Earliest later time `ladder::attempt` returns a different count, which is the
/// window restarting. The count is not a timestamp.
fn ladder_restart(
    flow: &Flow,
    runtime: &RuntimeState,
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
) -> Option<i64> {
    let here = attempt_count(flow, runtime, now, offset, day_starts);
    first_true(now, end, offset, day_starts, |at| {
        attempt_count(flow, runtime, at, offset, day_starts) != here
    })
}

fn attempt_count(
    flow: &Flow,
    runtime: &RuntimeState,
    at: i64,
    offset: i32,
    day_starts: i32,
) -> i32 {
    let ctx = EvalContext {
        now_unix_ms: at,
        utc_offset_minutes: offset,
        day_starts_minute: day_starts,
        attempts: runtime.attempts.clone(),
        trusted_unix_ms: at,
        ..EvalContext::default()
    };
    crate::ladder::attempt(flow, &ctx)
}

/// First `t` in `(now, end]` where `still_same` becomes false.
/// A matching end does not erase an earlier flip. Minute steps keep a
/// usage-day edge from hiding one.
fn first_change(
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
    still_same: impl Fn(i64) -> bool,
) -> Option<i64> {
    if now >= end {
        return None;
    }
    let mut marks = Vec::new();
    let mut cursor = now.saturating_add(MINUTE_MS);
    while cursor < end {
        marks.push(cursor);
        cursor = cursor.saturating_add(MINUTE_MS);
    }
    let mut edge = next_usage_day_edge(now, offset, day_starts);
    while edge < end {
        if edge > now {
            marks.push(edge);
        }
        edge = next_usage_day_edge(edge, offset, day_starts);
    }
    marks.push(end);
    marks.sort_unstable();
    marks.dedup();
    let mut prev = now;
    for mark in marks {
        if still_same(mark) {
            prev = mark;
            continue;
        }
        return Some(refine(prev, mark, &still_same));
    }
    None
}

/// First `t` in `(now, end]` where `pred` is true, even when it is false again at `end`.
fn first_true(
    now: i64,
    end: i64,
    offset: i32,
    day_starts: i32,
    pred: impl Fn(i64) -> bool,
) -> Option<i64> {
    first_change(now, end, offset, day_starts, |at| !pred(at))
}

fn refine(prev: i64, mark: i64, still_same: &impl Fn(i64) -> bool) -> i64 {
    let mut lo = prev.saturating_add(1);
    let mut hi = mark;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if still_same(mid) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn quota_bits(
    bundle: &PolicyBundle,
    request: &SimulationRequest,
    at: i64,
    offset: i32,
    day_starts: i32,
) -> Vec<bool> {
    let counters = fold_counters(&samples(request, at, offset), day_starts, at, offset);
    let ctx = EvalContext {
        now_unix_ms: at,
        utc_offset_minutes: offset,
        day_starts_minute: day_starts,
        usage: counters,
        trusted_unix_ms: at,
        ..EvalContext::default()
    };
    let matcher = Matcher::new(&bundle.extensions);
    let gates = Gates {
        ctx: &ctx,
        matcher: &matcher,
        profiles: &bundle.profiles,
    };
    let mut bits = Vec::new();
    for flow in &bundle.flows {
        for quota in quotas(flow) {
            let gate = Gate {
                kind: Some(gate::Kind::Quota(quota)),
                ..Gate::default()
            };
            bits.push(gates.passes(Some(&gate), &flow.selects));
        }
    }
    bits
}

fn quotas(flow: &Flow) -> Vec<QuotaGate> {
    let mut out = Vec::new();
    collect_quotas(flow.gate.as_ref(), &mut out);
    if let Some(ladder) = &flow.respond {
        for step in &ladder.steps {
            collect_quotas(step.gate.as_ref(), &mut out);
        }
    }
    out
}

fn collect_quotas(gate: Option<&Gate>, out: &mut Vec<QuotaGate>) {
    let Some(kind) = gate.and_then(|gate| gate.kind.as_ref()) else {
        return;
    };
    match kind {
        gate::Kind::Quota(quota) => out.push(quota.clone()),
        gate::Kind::All(list) | gate::Kind::Any(list) => {
            for child in &list.gates {
                collect_quotas(Some(child), out);
            }
        }
        gate::Kind::Negate(inner) => collect_quotas(Some(inner), out),
        _ => {}
    }
}

fn cooldown_minutes(bundle: &PolicyBundle) -> Vec<i32> {
    let mut out = Vec::new();
    for flow in &bundle.flows {
        collect_cooldowns(flow.gate.as_ref(), &mut out);
        if let Some(ladder) = &flow.respond {
            for step in &ladder.steps {
                collect_cooldowns(step.gate.as_ref(), &mut out);
            }
        }
    }
    out
}

fn collect_cooldowns(gate: Option<&Gate>, out: &mut Vec<i32>) {
    let Some(kind) = gate.and_then(|gate| gate.kind.as_ref()) else {
        return;
    };
    match kind {
        gate::Kind::Cooldown(CooldownGate { use_minutes, .. }) => out.push(*use_minutes),
        gate::Kind::All(list) | gate::Kind::Any(list) => {
            for child in &list.gates {
                collect_cooldowns(Some(child), out);
            }
        }
        gate::Kind::Negate(inner) => collect_cooldowns(Some(inner), out),
        _ => {}
    }
}

/// Session `note` stores at `to`, replaying from `from`.
/// Once a cooldown stores `use_minutes`, that flow's block lockout applies to
/// later steps of this probe, so `note` can clear them.
fn session_at(
    bundle: &PolicyBundle,
    continuous: &ContinuousUse,
    from: i64,
    to: i64,
    app: &str,
    offset: i32,
    day_starts: i32,
    runtime: &RuntimeState,
) -> i32 {
    let mut continuous = continuous.clone();
    let mut runtime = runtime.clone();
    let mut cursor = from;
    let mut session = note_at(&mut continuous, cursor, app, offset, day_starts, &runtime);
    arm_cooldown(bundle, session, cursor, &mut runtime);
    while cursor < to {
        let next = cursor.saturating_add(MINUTE_MS).min(to);
        if next <= cursor {
            break;
        }
        cursor = next;
        session = note_at(&mut continuous, cursor, app, offset, day_starts, &runtime);
        arm_cooldown(bundle, session, cursor, &mut runtime);
    }
    session
}

fn arm_cooldown(bundle: &PolicyBundle, session: i32, at: i64, runtime: &mut RuntimeState) {
    for flow in &bundle.flows {
        let reached = flow_cooldown_minutes(flow)
            .into_iter()
            .any(|minutes| minutes > 0 && session >= minutes);
        if !reached {
            continue;
        }
        let minutes = flow_lockout_minutes(flow);
        if minutes <= 0 {
            continue;
        }
        let until = at.saturating_add(i64::from(minutes).saturating_mul(MINUTE_MS));
        if runtime
            .lockouts
            .iter()
            .any(|lockout| lockout.flow_id == flow.id && lockout.until_unix_ms >= until)
        {
            continue;
        }
        runtime.lockouts.push(Lockout {
            flow_id: flow.id.clone(),
            until_unix_ms: until,
            ..Lockout::default()
        });
    }
}

fn flow_cooldown_minutes(flow: &Flow) -> Vec<i32> {
    let mut out = Vec::new();
    collect_cooldowns(flow.gate.as_ref(), &mut out);
    if let Some(ladder) = &flow.respond {
        for step in &ladder.steps {
            collect_cooldowns(step.gate.as_ref(), &mut out);
        }
    }
    out
}

fn flow_lockout_minutes(flow: &Flow) -> i32 {
    let Some(ladder) = &flow.respond else {
        return 0;
    };
    ladder
        .steps
        .iter()
        .find_map(|step| match &step.action {
            Some(response_step::Action::Block(block)) => Some(block.lockout_minutes),
            _ => None,
        })
        .unwrap_or(0)
}

fn note_at(
    continuous: &mut ContinuousUse,
    at: i64,
    app: &str,
    offset: i32,
    day_starts: i32,
    runtime: &RuntimeState,
) -> i32 {
    let mut ctx = EvalContext {
        now_unix_ms: at,
        utc_offset_minutes: offset,
        day_starts_minute: day_starts,
        trusted_unix_ms: at,
        lockouts: runtime.lockouts.clone(),
        ..EvalContext::default()
    };
    let event = hit(at, app, 0, 0, UsageCut::Start);
    continuous.note(&mut ctx, &event);
    ctx.session_minutes
}

pub(super) fn counters_at(request: &SimulationRequest, at: i64) -> Vec<UsageCounter> {
    let Some(fork) = request.initial_usage.as_ref() else {
        return Vec::new();
    };
    fold_counters(
        &samples(request, at, fork.utc_offset_minutes),
        fork.day_starts_minute,
        at,
        fork.utc_offset_minutes,
    )
}

fn samples(request: &SimulationRequest, at: i64, offset: i32) -> Vec<SampleAt> {
    let mut out = Vec::new();
    for item in &request.observations {
        if item.app_id.is_empty() || item.foreground_ms <= 0 {
            continue;
        }
        out.push(sample(
            &item.app_id,
            item.start_unix_ms,
            item.foreground_ms,
            offset,
        ));
    }
    for item in &request.hypothetical_use {
        let start = item.start_unix_ms;
        let end = start.saturating_add(i64::from(item.minutes.max(0)).saturating_mul(MINUTE_MS));
        let clipped = if at <= start {
            0
        } else {
            at.min(end).saturating_sub(start)
        };
        if item.app_id.is_empty() || clipped <= 0 {
            continue;
        }
        out.push(sample(&item.app_id, start, clipped, offset));
    }
    out
}

fn sample(app: &str, start: i64, foreground_ms: i64, offset: i32) -> SampleAt {
    SampleAt {
        sample: UsageSample {
            app_id: app.to_owned(),
            start_unix_ms: start,
            foreground_ms,
            ..UsageSample::default()
        },
        utc_offset_minutes: offset,
    }
}

fn emit(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    request: &SimulationRequest,
    walked: &mut Walked,
    runtime: &mut RuntimeState,
    continuous: &mut ContinuousUse,
    at: i64,
    app: &str,
    kind: UsageCut,
    clock: bool,
    offset: i32,
    day_starts: i32,
) {
    let counters = counters_at(request, at);
    let event = if clock {
        clock_event(
            at,
            app,
            compiled.policy_revision,
            runtime.state_revision,
            kind,
        )
    } else {
        hit(
            at,
            app,
            compiled.policy_revision,
            runtime.state_revision,
            kind,
        )
    };
    let session = note_at(continuous, at, app, offset, day_starts, runtime);
    let step = {
        let mut snapshot = Snapshot::new(at, offset, app, "", true, &event);
        snapshot.usage = &counters;
        snapshot.session_minutes = session;
        snapshot.day_starts_minute = day_starts;
        transition(bundle, compiled, &snapshot, runtime)
    };
    if let Ok(next) = RuntimeState::decode(step.runtime_wire.as_slice()) {
        *runtime = next;
    }
    walked.lowered.push(LoweredPoint {
        at_unix_ms: at,
        cut: kind.into(),
        event: Some(event),
    });
    walked.transitions.push(step);
}

fn hit(at: i64, app: &str, policy_revision: i64, state_revision: i64, kind: UsageCut) -> Event {
    Event {
        at_unix_ms: at,
        event_id: format!("walk-{at}-{}", kind as i32),
        policy_revision,
        state_revision,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: app.to_owned(),
            source: HitSource::Foreground.into(),
            selectors: vec![app_ref(app)],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn clock_event(
    at: i64,
    app: &str,
    policy_revision: i64,
    state_revision: i64,
    kind: UsageCut,
) -> Event {
    Event {
        at_unix_ms: at,
        event_id: format!("walk-{at}-{}", kind as i32),
        policy_revision,
        state_revision,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: cut_reason(kind).into(),
            foreground: Some(SelectorHit {
                app_id: app.to_owned(),
                source: HitSource::Foreground.into(),
                selectors: vec![app_ref(app)],
                ..SelectorHit::default()
            }),
            scheduled_revision: policy_revision,
            ..ClockBoundary::default()
        })),
        ..Event::default()
    }
}

fn cut_reason(kind: UsageCut) -> &'static str {
    match kind {
        UsageCut::Schedule => "schedule",
        UsageCut::Hold => "hold",
        UsageCut::Reset => "reset",
        _ => "clock",
    }
}

fn app_ref(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: package.into(),
        ..SelectorRef::default()
    }
}
