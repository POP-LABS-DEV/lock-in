//! Response ladders: which step fires for this attempt, and how strict it is.

use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Flow, LadderReset, ResponseLadder, ResponseStep,
    response_step,
};

use crate::gate::Gates;

const MINUTE_MS: i64 = 60_000;

/// The attempt this hit would be, counting from 1, after the ladder's reset rule.
pub fn attempt(flow: &Flow, ctx: &EvalContext) -> i32 {
    let Some(previous) = ctx.attempts.iter().find(|a| a.flow_id == flow.id) else {
        return 1;
    };
    let ladder = flow.respond.as_ref();
    let expired = match ladder.map_or(LadderReset::Day, ResponseLadder::reset) {
        LadderReset::Never => false,
        LadderReset::Rolling => {
            let minutes = i64::from(ladder.map_or(0, |l| l.reset_minutes));
            ctx.now_unix_ms - previous.window_started_unix_ms > minutes * MINUTE_MS
        }
        LadderReset::Unspecified | LadderReset::Day => {
            local_day(ctx.now_unix_ms, ctx) != local_day(previous.window_started_unix_ms, ctx)
        }
    };
    if expired {
        1
    } else {
        previous.count.saturating_add(1)
    }
}

pub(crate) fn local_day(at_unix_ms: i64, ctx: &EvalContext) -> i64 {
    local_day_at(at_unix_ms, ctx.utc_offset_minutes, ctx.day_starts_minute)
}

/// Usage day containing `at_unix_ms`. `day_starts_minute` shifts the boundary.
/// Schedules still use the clock in `gate`, so this does not move a window.
#[must_use]
pub fn local_day_at(at_unix_ms: i64, utc_offset_minutes: i32, day_starts_minute: i32) -> i64 {
    let shift = i64::from(utc_offset_minutes) - i64::from(day_starts_minute);
    (at_unix_ms.div_euclid(MINUTE_MS) + shift).div_euclid(1440)
}

/// Next usage-day boundary after `at_unix_ms`, clamped at least one minute ahead.
#[must_use]
pub fn next_day_start_unix_ms(
    at_unix_ms: i64,
    utc_offset_minutes: i32,
    day_starts_minute: i32,
) -> i64 {
    let shift = i64::from(utc_offset_minutes) - i64::from(day_starts_minute);
    let day = local_day_at(at_unix_ms, utc_offset_minutes, day_starts_minute);
    let next_boundary = day
        .saturating_add(1)
        .saturating_mul(1440)
        .saturating_sub(shift)
        .saturating_mul(MINUTE_MS);
    next_boundary.max(at_unix_ms.saturating_add(MINUTE_MS))
}

/// The last step whose attempt threshold and gate pass.
/// A missing ladder, or one with no steps, is the implicit block.
pub fn pick(flow: &Flow, attempt: i32, gates: &Gates<'_>) -> Option<(usize, ResponseStep)> {
    let steps = flow.respond.as_ref().map_or_default(|l| l.steps.as_slice());
    if steps.is_empty() {
        return Some((0, implicit_block()));
    }
    steps
        .iter()
        .enumerate()
        .rev()
        .find(|(_, step)| {
            step.from_attempt <= attempt && gates.passes(step.gate.as_ref(), &flow.selects)
        })
        .map(|(index, step)| (index, step.clone()))
}

/// The block `pick` returns when the ladder is missing or has no steps.
pub(crate) fn implicit_block() -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

/// Ladder classification compares. A missing or empty ladder is one implicit block,
/// which is the same step `pick` uses.
pub(crate) fn ladder_in_force(
    ladder: Option<&ResponseLadder>,
) -> std::borrow::Cow<'_, ResponseLadder> {
    match ladder {
        Some(ladder) if !ladder.steps.is_empty() => std::borrow::Cow::Borrowed(ladder),
        _ => std::borrow::Cow::Owned(ResponseLadder {
            steps: vec![implicit_block()],
            ..ResponseLadder::default()
        }),
    }
}

pub fn decision(step: &ResponseStep) -> Decision {
    use response_step::Action;
    match step.action.as_ref() {
        None => Decision::Allow,
        Some(Action::Warn(_)) => Decision::Warn,
        Some(
            Action::Reflect(_)
            | Action::WhyPrompt(_)
            | Action::Delay(_)
            | Action::DisplayFilter(_)
            | Action::Ping(_),
        ) => Decision::Friction,
        Some(
            Action::Redirect(_)
            | Action::HideSurface(_)
            | Action::Block(_)
            | Action::StopMedia(_)
            | Action::Alarm(_),
        ) => Decision::Block,
    }
}

pub fn strictness(decision: Decision) -> u8 {
    match decision {
        Decision::Unspecified | Decision::Allow => 0,
        Decision::Warn => 1,
        Decision::Friction => 2,
        Decision::Block => 3,
    }
}

pub fn lockout_minutes(step: &ResponseStep) -> i32 {
    match step.action.as_ref() {
        Some(response_step::Action::Block(block)) => block.lockout_minutes,
        _ => 0,
    }
}

/// Seconds the open must wait. Zero means this step is not a timed pause.
pub fn delay_seconds(step: &ResponseStep) -> i32 {
    match step.action.as_ref() {
        Some(response_step::Action::Delay(delay)) if delay.seconds > 0 => delay.seconds,
        _ => 0,
    }
}
