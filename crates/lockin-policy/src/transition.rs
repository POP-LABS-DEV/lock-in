//! One pure step from a compiled policy, a platform snapshot, and the prior runtime.
//!
//! No file IO, no clock read, no network, and no Android call. Session minutes are
//! whatever the snapshot already stored. This function does not add to them.

#[path = "transition_plan.rs"]
mod plan;
#[path = "transition_state.rs"]
mod state;

use lockin_proto::commitment::v1::Grant;
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{
    CompiledFlow, CompiledPolicy, Diagnostic, EffectIntent, EvalContext, Event, Flow, HitSource,
    Lockout, Transition, TransitionStatus, UsageCounter, WakeUp, event, response_step,
};
use lockin_proto::sync::v1::{OutboxRecord, PolicyBundle, RuntimeState, outbox_record::Body};
use prost::Message;

use crate::gate::{Gates, profile_active};
use crate::select::{Matcher, hit_selectors};
use crate::suspended;
use plan::{Fact, block_step, condition, note, pick_step};
use state::{
    distinct_ids, due_wake, keep_deadline, next_wake, note_foreground, open_until, remember,
    stored_count, write_attempt,
};

const EVENT_WINDOW: usize = 256;
const OUTBOX_WINDOW: usize = 1000;
const APPS: &str = "lockin.builtin.apps";

/// Facts the platform already knows. Nothing here is read from the device.
pub struct Snapshot<'a> {
    pub trusted_now_unix_ms: i64,
    pub utc_offset_minutes: i32,
    pub foreground_package: &'a str,
    pub device_id: &'a str,
    pub continuity_proven: bool,
    pub event: &'a Event,
    pub usage: &'a [UsageCounter],
    /// Active leases, such as night passes. They suspend the flows they cover.
    pub grants: &'a [Grant],
    pub signals: &'a [SignalValue],
    pub session_minutes: i32,
    pub day_starts_minute: i32,
}

impl<'a> Snapshot<'a> {
    #[must_use]
    pub fn new(
        trusted_now_unix_ms: i64,
        utc_offset_minutes: i32,
        foreground_package: &'a str,
        device_id: &'a str,
        continuity_proven: bool,
        event: &'a Event,
    ) -> Self {
        Self {
            trusted_now_unix_ms,
            utc_offset_minutes,
            foreground_package,
            device_id,
            continuity_proven,
            event,
            usage: &[],
            grants: &[],
            signals: &[],
            session_minutes: 0,
            day_starts_minute: 0,
        }
    }
}

/// `bundle` is the authoring document `compiled` was built from.
/// [`CompiledPolicy`] carries diagnostics and node ids, not the flow bodies.
#[must_use]
pub fn transition(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    snapshot: &Snapshot<'_>,
    prior: &RuntimeState,
) -> Transition {
    let event = snapshot.event;
    // A zero state revision is unset, so a caller that does not track revisions is not stale.
    if event.policy_revision != compiled.policy_revision
        || (event.state_revision != 0 && event.state_revision != prior.state_revision)
    {
        return stopped(snapshot, prior, TransitionStatus::RejectedStale, "stale");
    }
    if let Some(clock) = state::clock(event)
        && clock.scheduled_revision != 0
        && clock.scheduled_revision != compiled.policy_revision
    {
        return stopped(
            snapshot,
            prior,
            TransitionStatus::RejectedTime,
            "scheduled_revision",
        );
    }
    if !event.event_id.is_empty()
        && prior
            .applied_event_ids
            .iter()
            .any(|id| id == &event.event_id)
    {
        return stopped(snapshot, prior, TransitionStatus::Applied, "duplicate");
    }
    if !snapshot.continuity_proven {
        return stopped(snapshot, prior, TransitionStatus::Held, "continuity");
    }
    apply(bundle, compiled, snapshot, prior)
}

fn apply(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    snapshot: &Snapshot<'_>,
    prior: &RuntimeState,
) -> Transition {
    let now = snapshot.trusted_now_unix_ms;
    let mut runtime = prior.clone();
    if !snapshot.event.event_id.is_empty() {
        keep_event_window(&mut runtime);
        runtime
            .applied_event_ids
            .push(snapshot.event.event_id.clone());
    }
    let ctx = context(snapshot, prior);
    let matcher = Matcher::new(&bundle.extensions);
    let hits = observation_hits(snapshot, bundle);
    let gates = Gates {
        ctx: &ctx,
        matcher: &matcher,
        profiles: &bundle.profiles,
    };
    let entering = is_foreground_entry(snapshot, prior);
    let mut trace = Vec::new();
    let mut effects = Vec::new();
    let mut held = false;

    for flow in &bundle.flows {
        let Some(compiled_flow) = compiled.flows.iter().find(|item| item.flow_id == flow.id) else {
            continue;
        };
        let branch_hit = !flow.punishments.is_empty()
            && flow
                .punishments
                .iter()
                .any(|branch| crate::punishment_branch_matches(&matcher, flow, branch, &hits));
        if !flow_applies(flow, bundle, &ctx) || (!matcher.flow_matches(flow, &hits) && !branch_hit)
        {
            continue;
        }
        let has_branches = !flow.punishments.is_empty();
        if hard(compiled_flow) || (!has_branches && ladder_empty(flow)) {
            held = true;
            trace.extend(compiled_flow.diagnostics.iter().cloned());
            if !has_branches
                && ladder_empty(flow)
                && !trace.iter().any(|item| item.code == "empty_ladder")
            {
                trace.push(note(
                    "empty_ladder",
                    "empty ladder is not an implicit block",
                ));
            }
            continue;
        }
        let fact = condition(flow, &gates, &mut trace);
        let locked = open_until(&runtime, &flow.id, now);
        if fact == Fact::Unknown {
            held = true;
            trace.push(note("missing_input", "hold"));
            if locked.is_some() {
                emit_block(
                    flow,
                    stored_count(&runtime, &flow.id),
                    &gates,
                    &matcher,
                    &hits,
                    &ctx,
                    &mut runtime,
                    &mut effects,
                );
            }
            continue;
        }
        if fact == Fact::False && locked.is_none() {
            if runtime
                .open_episodes
                .iter()
                .any(|episode| episode.flow_id == flow.id)
            {
                trace.push(Diagnostic {
                    node_id: flow.id.clone(),
                    code: "release".into(),
                    detail: flow.id.clone(),
                });
            }
            continue;
        }
        // A true gate with no stored attempt is attempt 1, including a wake and the
        // callback that ends a hold. A stored attempt grows only on a new entry.
        let stored = stored_count(&runtime, &flow.id);
        let should_write = fact == Fact::True && (entering || stored == 0);
        let count = if should_write {
            crate::ladder::attempt(flow, &ctx)
        } else {
            stored
        };
        if snapshot.foreground_package.is_empty() {
            continue;
        }
        if emit_block(
            flow,
            count,
            &gates,
            &matcher,
            &hits,
            &ctx,
            &mut runtime,
            &mut effects,
        ) {
            if should_write {
                write_attempt(&mut runtime, &flow.id, count, now);
            }
            remember(&mut runtime, &flow.id, snapshot.foreground_package, now);
        } else {
            held = true;
            trace.push(note("unavailable", "no executable actuator"));
        }
    }

    if is_foreground_hit(snapshot.event) {
        if snapshot.foreground_package.is_empty() {
            runtime.open_episodes.clear();
        } else {
            note_foreground(&mut runtime, snapshot.foreground_package, now);
        }
    } else if is_empty_clock(snapshot) {
        runtime.open_episodes.clear();
    }

    let mut wake_ups = Vec::new();
    if let Some(due) = due_wake(snapshot.event, compiled.policy_revision) {
        wake_ups.push(due);
    }
    if let Some(at) = next_wake(bundle, compiled, &runtime, now, snapshot.utc_offset_minutes) {
        wake_ups.push(WakeUp {
            wake_id: "next".into(),
            at_unix_ms: at,
            reason: "schedule".into(),
            scheduled_revision: compiled.policy_revision,
        });
    }

    let (status, runtime_wire) = if held && effects.is_empty() {
        (TransitionStatus::Held, prior.encode_to_vec())
    } else {
        let Some(revision) = runtime.state_revision.checked_add(1) else {
            return stopped(
                snapshot,
                prior,
                TransitionStatus::Held,
                "state_revision_exhausted",
            );
        };
        let record_count = effects.len() + usize::from(!snapshot.event.event_id.is_empty());
        if u64::try_from(record_count)
            .ok()
            .and_then(|count| runtime.outbox_sequence.checked_add(count))
            .is_none()
        {
            return stopped(
                snapshot,
                prior,
                TransitionStatus::Held,
                "outbox_sequence_exhausted",
            );
        }
        if !snapshot.event.event_id.is_empty() {
            append_outbox(
                &mut runtime,
                Body::Event(snapshot.event.encode_to_vec()),
                now,
            );
        }
        for effect in &effects {
            append_outbox(
                &mut runtime,
                Body::EffectIntent(effect.encode_to_vec()),
                now,
            );
        }
        runtime.state_revision = revision;
        (TransitionStatus::Applied, runtime.encode_to_vec())
    };
    Transition {
        event_id: snapshot.event.event_id.clone(),
        at_unix_ms: now,
        effects,
        wake_ups,
        runtime_wire,
        status: status.into(),
        trace,
    }
}

/// Bounded FIFO: keep room for one new id by dropping the oldest.
fn keep_event_window(runtime: &mut RuntimeState) {
    if distinct_ids(&runtime.applied_event_ids) < EVENT_WINDOW {
        return;
    }
    let drop_count = runtime
        .applied_event_ids
        .len()
        .saturating_add(1)
        .saturating_sub(EVENT_WINDOW);
    runtime.applied_event_ids.drain(..drop_count);
}

fn append_outbox(runtime: &mut RuntimeState, body: Body, now: i64) {
    runtime.outbox_sequence += 1;
    runtime.outbox.push(OutboxRecord {
        id: format!("o-{:020}", runtime.outbox_sequence),
        at_unix_ms: now,
        body: Some(body),
        ..OutboxRecord::default()
    });
    let drop_count = runtime.outbox.len().saturating_sub(OUTBOX_WINDOW);
    runtime.outbox.drain(..drop_count);
    runtime.outbox_overflow_count = runtime
        .outbox_overflow_count
        .saturating_add(u64::try_from(drop_count).unwrap_or(u64::MAX));
}

#[allow(clippy::too_many_arguments)]
fn emit_block(
    flow: &Flow,
    count: i32,
    gates: &Gates<'_>,
    matcher: &Matcher,
    hits: &[SelectorRef],
    ctx: &EvalContext,
    runtime: &mut RuntimeState,
    effects: &mut Vec<EffectIntent>,
) -> bool {
    let now = ctx.now_unix_ms;
    if !flow.punishments.is_empty() {
        let mut emitted = false;
        for branch in &flow.punishments {
            if !crate::punishment_branch_matches(matcher, flow, branch, hits) {
                continue;
            }
            if branch.trigger_gate.is_some()
                && !gates.passes(branch.trigger_gate.as_ref(), &flow.selects)
                && open_until(runtime, &flow.id, now).is_none()
            {
                continue;
            }
            if branch.clear_gate.is_some()
                && gates.passes(branch.clear_gate.as_ref(), &flow.selects)
            {
                continue;
            }
            let proxy = Flow {
                id: flow.id.clone(),
                selects: flow.selects.clone(),
                respond: branch.respond.clone().or_else(|| flow.respond.clone()),
                ..Flow::default()
            };
            let Some(step) = pick_step(&proxy, count, gates)
                .or_else(|| open_until(runtime, &flow.id, now).and_then(|_| block_step(&proxy)))
            else {
                continue;
            };
            let until = crate::compute_branch_lockout_until(branch, step, ctx, 0);
            if until > now {
                keep_deadline_until(runtime, &flow.id, &branch.id, now, until);
            }
            let node_id = if step.node_id.is_empty() {
                branch.id.clone()
            } else {
                step.node_id.clone()
            };
            effects.push(EffectIntent {
                id: format!("{}:{node_id}", flow.id),
                flow_id: flow.id.clone(),
                node_id,
                at_unix_ms: now,
                step: Some(step.clone()),
            });
            emitted = true;
        }
        if emitted {
            return true;
        }
    }
    let Some(step) = pick_step(flow, count, gates)
        .or_else(|| open_until(runtime, &flow.id, now).and_then(|_| block_step(flow)))
    else {
        return false;
    };
    match step.action.as_ref() {
        Some(response_step::Action::Block(block)) => {
            if block.lockout_minutes > 0 {
                keep_deadline(runtime, &flow.id, now, block.lockout_minutes);
            }
            if block.lockout_rest_of_day {
                let until = crate::ladder::next_day_start_unix_ms(
                    now,
                    ctx.utc_offset_minutes,
                    ctx.day_starts_minute,
                );
                keep_deadline_until(runtime, &flow.id, "", now, until);
            }
            let effect = EffectIntent {
                id: format!("{}:{}", flow.id, step.node_id),
                flow_id: flow.id.clone(),
                node_id: step.node_id.clone(),
                at_unix_ms: now,
                step: Some(step.clone()),
            };
            effects.push(effect);
            true
        }
        Some(
            response_step::Action::Warn(_)
            | response_step::Action::Reflect(_)
            | response_step::Action::WhyPrompt(_)
            | response_step::Action::Delay(_)
            | response_step::Action::Redirect(_)
            | response_step::Action::HideSurface(_)
            | response_step::Action::DisplayFilter(_)
            | response_step::Action::Ping(_)
            | response_step::Action::StopMedia(_)
            | response_step::Action::Alarm(_),
        ) => {
            let effect = EffectIntent {
                id: format!("{}:{}", flow.id, step.node_id),
                flow_id: flow.id.clone(),
                node_id: step.node_id.clone(),
                at_unix_ms: now,
                step: Some(step.clone()),
            };
            effects.push(effect);
            true
        }
        _ => false,
    }
}

fn keep_deadline_until(
    runtime: &mut RuntimeState,
    flow_id: &str,
    branch_id: &str,
    now: i64,
    until: i64,
) {
    if until <= now {
        return;
    }
    if let Some(existing) = runtime
        .lockouts
        .iter_mut()
        .find(|lockout| lockout.flow_id == flow_id && lockout.branch_id == branch_id)
    {
        if until > existing.until_unix_ms {
            existing.until_unix_ms = until;
        }
        return;
    }
    runtime.lockouts.push(Lockout {
        flow_id: flow_id.to_owned(),
        until_unix_ms: until,
        branch_id: branch_id.to_owned(),
    });
}

fn stopped(
    snapshot: &Snapshot<'_>,
    prior: &RuntimeState,
    status: TransitionStatus,
    code: &str,
) -> Transition {
    Transition {
        event_id: snapshot.event.event_id.clone(),
        at_unix_ms: snapshot.trusted_now_unix_ms,
        runtime_wire: prior.encode_to_vec(),
        status: status.into(),
        trace: vec![note(code, code)],
        ..Transition::default()
    }
}

fn context(snapshot: &Snapshot<'_>, prior: &RuntimeState) -> EvalContext {
    EvalContext {
        now_unix_ms: snapshot.trusted_now_unix_ms,
        utc_offset_minutes: snapshot.utc_offset_minutes,
        day_starts_minute: snapshot.day_starts_minute,
        signals: snapshot.signals.to_vec(),
        usage: snapshot.usage.to_vec(),
        grants: snapshot.grants.to_vec(),
        attempts: prior.attempts.clone(),
        device_id: snapshot.device_id.to_owned(),
        trusted_unix_ms: snapshot.trusted_now_unix_ms,
        session_minutes: snapshot.session_minutes,
        lockouts: prior.lockouts.clone(),
        reflects: prior.reflects.clone(),
        pauses: prior.pauses.clone(),
        strikes: prior.strikes.clone(),
        ..EvalContext::default()
    }
}

fn flow_applies(flow: &Flow, bundle: &PolicyBundle, ctx: &EvalContext) -> bool {
    if !flow.enabled || suspended(flow, bundle, ctx) {
        return false;
    }
    if !flow.profile_id.is_empty()
        && !bundle
            .profiles
            .iter()
            .any(|profile| profile.id == flow.profile_id && profile_active(profile, ctx))
    {
        return false;
    }
    crate::device_scope_matches(flow.device_scope.as_ref(), ctx)
}

fn hard(flow: &CompiledFlow) -> bool {
    flow.diagnostics
        .iter()
        .any(|item| item.code == "not_executable" || item.code == "unavailable")
}

fn ladder_empty(flow: &Flow) -> bool {
    flow.respond
        .as_ref()
        .is_none_or(|ladder| ladder.steps.is_empty())
}

fn observation_hits(snapshot: &Snapshot<'_>, bundle: &PolicyBundle) -> Vec<SelectorRef> {
    let hit = match snapshot.event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => Some(hit),
        Some(event::Kind::Clock(boundary)) => boundary.foreground.as_ref(),
        _ => None,
    };
    let mut hits = if let Some(hit) = hit
        && !hit.selectors.is_empty()
    {
        hit_selectors(&hit.selectors, &hit.detections, bundle.categories.as_ref())
    } else if !snapshot.foreground_package.is_empty() {
        vec![app_selector(snapshot.foreground_package)]
    } else {
        Vec::new()
    };
    crate::append_app_list_selectors(bundle, hit, snapshot.foreground_package, &mut hits);
    hits
}

fn app_selector(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.to_owned(),
        kind: "app".into(),
        key: package.to_owned(),
        ..SelectorRef::default()
    }
}

fn is_foreground_hit(event: &Event) -> bool {
    matches!(
        event.kind.as_ref(),
        Some(event::Kind::Hit(hit)) if hit.source() == HitSource::Foreground
    )
}

fn is_foreground_entry(snapshot: &Snapshot<'_>, prior: &RuntimeState) -> bool {
    is_foreground_hit(snapshot.event)
        && !snapshot.foreground_package.is_empty()
        && !prior
            .open_episodes
            .iter()
            .any(|episode| episode.target_key == snapshot.foreground_package)
}

/// Next schedule edge after `now`, from the windows [`plan::next_boundary`] already uses.
#[must_use]
pub(crate) fn next_schedule_edge(
    bundle: &PolicyBundle,
    now: i64,
    offset_minutes: i32,
) -> Option<i64> {
    let mut windows = Vec::new();
    for flow in &bundle.flows {
        if let Some(gate) = &flow.gate {
            plan::schedule_windows(gate, &mut windows);
        }
        if let Some(ladder) = &flow.respond {
            for step in &ladder.steps {
                if let Some(gate) = &step.gate {
                    plan::schedule_windows(gate, &mut windows);
                }
            }
        }
    }
    let day_starts = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);
    plan::next_boundary(now, offset_minutes, day_starts, &windows)
}

/// Earliest schedule edge or stored hold after `now`.
///
/// The schedule candidate is [`next_schedule_edge`], which asks [`plan::next_boundary`]
/// for the next window start or end. A lockout contributes the `until_unix_ms`
/// already stored on `runtime`. This does not write, does not add minutes, and
/// does not turn a quota or cooldown into a wake when usage is absent.
#[must_use]
pub fn next_static_wake(
    bundle: &PolicyBundle,
    runtime: &RuntimeState,
    now: i64,
    offset_minutes: i32,
) -> Option<i64> {
    let mut best = next_schedule_edge(bundle, now, offset_minutes);
    for lockout in &runtime.lockouts {
        let at = lockout.until_unix_ms;
        if at > now {
            best = Some(best.map_or(at, |have| have.min(at)));
        }
    }
    best
}

fn is_empty_clock(snapshot: &Snapshot<'_>) -> bool {
    matches!(snapshot.event.kind.as_ref(), Some(event::Kind::Clock(_)))
        && snapshot.foreground_package.is_empty()
}

#[cfg(test)]
#[path = "transition_tests.rs"]
mod tests;
