//! Reflect countdown. The ladder calls it friction. The hold lasts `seconds`.

use lockin_proto::policy::v1::{
    Decision, EvalContext, ReflectHold, ResponseStep, Verdict, response_step,
};

const SECOND_MS: i64 = 1_000;

pub(crate) struct Hold {
    pub decision: Decision,
    pub ends_at_unix_ms: i64,
}

/// A reflect step stays friction until its countdown elapses, then the user may continue.
pub(crate) fn apply(
    flow_id: &str,
    ctx: &EvalContext,
    step: &ResponseStep,
    decision: Decision,
) -> Hold {
    let Some(seconds) = reflect_seconds(step, decision) else {
        return Hold {
            decision,
            ends_at_unix_ms: 0,
        };
    };
    if let Some(ready) = stored_ready(ctx, flow_id) {
        if ctx.now_unix_ms >= ready {
            return Hold {
                decision: Decision::Allow,
                ends_at_unix_ms: ready,
            };
        }
        return Hold {
            decision: Decision::Friction,
            ends_at_unix_ms: ready,
        };
    }
    Hold {
        decision: Decision::Friction,
        ends_at_unix_ms: ctx
            .now_unix_ms
            .saturating_add(i64::from(seconds) * SECOND_MS),
    }
}

/// Stores a reflect countdown from `verdict` onto `ctx`.
///
/// [`crate::evaluate`] only stamps `ends_at_unix_ms`. Call this with that same context
/// before the clock moves. An earlier deadline is kept, so a later evaluation does not
/// restart the wait.
pub fn write_reflect(ctx: &mut EvalContext, verdict: &Verdict) {
    let ready = verdict.ends_at_unix_ms;
    if verdict.decision() != Decision::Friction || verdict.flow_id.is_empty() || ready <= 0 {
        return;
    }
    let is_reflect = verdict
        .step
        .as_ref()
        .and_then(|step| step.action.as_ref())
        .is_some_and(|action| matches!(action, response_step::Action::Reflect(_)));
    if !is_reflect {
        return;
    }
    if let Some(existing) = ctx
        .reflects
        .iter_mut()
        .find(|hold| hold.flow_id == verdict.flow_id)
    {
        if existing.ready_at_unix_ms == 0 || ready < existing.ready_at_unix_ms {
            existing.ready_at_unix_ms = ready;
        }
        return;
    }
    ctx.reflects.push(ReflectHold {
        flow_id: verdict.flow_id.clone(),
        ready_at_unix_ms: ready,
    });
}

fn reflect_seconds(step: &ResponseStep, decision: Decision) -> Option<i32> {
    if decision != Decision::Friction {
        return None;
    }
    match step.action.as_ref() {
        Some(response_step::Action::Reflect(action)) if action.seconds > 0 => Some(action.seconds),
        _ => None,
    }
}

fn stored_ready(ctx: &EvalContext, flow_id: &str) -> Option<i64> {
    ctx.reflects
        .iter()
        .find(|hold| hold.flow_id == flow_id && hold.ready_at_unix_ms > 0)
        .map(|hold| hold.ready_at_unix_ms)
}
