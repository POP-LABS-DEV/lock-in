//! Editor pause. A delay step holds the open for `seconds`.
//! Leaving the foreground clears the pause, so the next open waits the full seconds again.

use lockin_proto::policy::v1::{
    Decision, DelayPause, EvalContext, Event, Flow, ResponseStep, SelectorHit, Verdict, event,
};

use crate::ladder;

const SECOND_MS: i64 = 1_000;

pub(crate) enum Stay {
    Holding {
        step_index: usize,
        step: Box<ResponseStep>,
        ends_at_unix_ms: i64,
    },
    Opened,
}

/// Holds the open on the delay step until its seconds elapse for this foreground.
///
/// A later ladder step does not run until that wait is stored and reached. Once it
/// is, a delay that is itself the picked step lets the open proceed.
pub(crate) fn apply(
    flow: &Flow,
    ctx: &EvalContext,
    target_key: &str,
    picked_index: usize,
    attempt: i32,
) -> Option<Stay> {
    let (step_index, step, seconds) = gating_delay(flow, attempt, picked_index)?;
    if let Some(ready) = stored_ready(ctx, &flow.id, target_key) {
        if ctx.now_unix_ms >= ready {
            if step_index == picked_index {
                return Some(Stay::Opened);
            }
            return None;
        }
        return Some(Stay::Holding {
            step_index,
            step: Box::new(step),
            ends_at_unix_ms: ready,
        });
    }
    Some(Stay::Holding {
        step_index,
        step: Box::new(step),
        ends_at_unix_ms: ctx
            .now_unix_ms
            .saturating_add(i64::from(seconds) * SECOND_MS),
    })
}

/// Stores a delay pause from `verdict` onto `ctx`, or clears it when the foreground leaves.
///
/// [`crate::evaluate`] only stamps `ends_at_unix_ms`. Call this with the same event.
/// The same target keeps the earlier deadline. A different app, or a clock with nothing
/// in front, drops the pause so the next open starts the wait over.
pub fn write_pause(ctx: &mut EvalContext, verdict: &Verdict, event: &Event) {
    let target = foreground_key(event);
    if target.is_empty() {
        ctx.pauses.clear();
        return;
    }
    ctx.pauses.retain(|pause| pause.target_key == target);
    let Some(step) = verdict.step.as_ref() else {
        return;
    };
    let seconds = ladder::delay_seconds(step);
    let ready = verdict.ends_at_unix_ms;
    if seconds <= 0
        || verdict.decision() != Decision::Friction
        || verdict.flow_id.is_empty()
        || ready <= 0
    {
        return;
    }
    if let Some(existing) = ctx
        .pauses
        .iter_mut()
        .find(|pause| pause.flow_id == verdict.flow_id)
    {
        if existing.ready_at_unix_ms == 0 || ready < existing.ready_at_unix_ms {
            existing.ready_at_unix_ms = ready;
        }
        return;
    }
    ctx.pauses.push(DelayPause {
        flow_id: verdict.flow_id.clone(),
        ready_at_unix_ms: ready,
        target_key: target,
    });
}

fn gating_delay(
    flow: &Flow,
    attempt: i32,
    picked_index: usize,
) -> Option<(usize, ResponseStep, i32)> {
    let steps = flow.respond.as_ref()?.steps.as_slice();
    steps
        .iter()
        .enumerate()
        .take(picked_index.saturating_add(1))
        .rev()
        .find_map(|(index, step)| {
            let seconds = ladder::delay_seconds(step);
            (step.from_attempt <= attempt && seconds > 0).then_some((index, step.clone(), seconds))
        })
}

fn stored_ready(ctx: &EvalContext, flow_id: &str, target_key: &str) -> Option<i64> {
    if target_key.is_empty() {
        return None;
    }
    ctx.pauses
        .iter()
        .find(|pause| {
            pause.flow_id == flow_id && pause.target_key == target_key && pause.ready_at_unix_ms > 0
        })
        .map(|pause| pause.ready_at_unix_ms)
}

pub(crate) fn foreground_key(event: &Event) -> String {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => hit_key(hit),
        Some(event::Kind::Clock(boundary)) => boundary.foreground.as_ref().map_or_default(hit_key),
        _ => String::new(),
    }
}

fn hit_key(hit: &SelectorHit) -> String {
    if !hit.app_id.is_empty() {
        return hit.app_id.clone();
    }
    hit.selectors
        .iter()
        .find(|selector| selector.kind == "app" && !selector.key.is_empty())
        .or_else(|| hit.selectors.first())
        .map_or_default(|selector| selector.key.clone())
}
