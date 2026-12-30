//! Interval alarm. Pure: the clock and the stop gate arrive as arguments.

use lockin_proto::alarm::v1::{AlarmDecision, AlarmOutcome, AlarmPlan, AlarmRing, AlarmState};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::extension::v1::{InstalledExtension, SelectorRef};
use lockin_proto::policy::v1::{EvalContext, Gate, Profile, SignalGate, gate};

use crate::gate::{Gates, in_window};
use crate::select::Matcher;

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 1_440;
const SEARCH_MINUTES: i64 = 8 * DAY_MINUTES;

/// Whether `plan.stop` passes.
///
/// An unset gate is not met, so a plan with no stop keeps ringing until the
/// caller disarms it. Quota selectors compare through `extensions`. A kind the
/// manifest does not declare compares as an exact key match.
#[must_use]
pub fn condition_met(
    plan: &AlarmPlan,
    ctx: &EvalContext,
    extensions: &[InstalledExtension],
    profiles: &[Profile],
) -> bool {
    let Some(stop) = plan.stop.as_ref() else {
        return false;
    };
    if stop.kind.is_none() {
        return false;
    }
    let matcher = Matcher::new(extensions);
    Gates {
        ctx,
        matcher: &matcher,
        profiles,
    }
    .passes(Some(stop), &[])
}

/// When a met stop gate next becomes false.
///
/// A schedule window clears on the next minute outside that window. A profile
/// clears at the end of its active window, or at `auto_off_at_unix_ms` when
/// that stamp is sooner. An enabled profile with neither has no edge, so this
/// returns 0 and the caller does not poll. Any other gate has no clock edge.
#[must_use]
pub fn next_stop_clear_unix_ms(plan: &AlarmPlan, ctx: &EvalContext, profiles: &[Profile]) -> i64 {
    match plan.stop.as_ref().and_then(|stop| stop.kind.as_ref()) {
        Some(gate::Kind::Schedule(schedule)) => next_outside(
            &schedule.windows,
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        ),
        Some(gate::Kind::Profile(named)) => profiles
            .iter()
            .find(|profile| profile.id == named.profile_id)
            .map_or(0, |profile| {
                profile_edge(
                    profile,
                    ctx.now_unix_ms,
                    ctx.utc_offset_minutes,
                    ctx.day_starts_minute,
                )
            }),
        _ => 0,
    }
}

/// Whether a set [`AlarmPlan::require`] does not pass.
///
/// Unset, or a gate with no kind, is not a hold. A signal or a quota that
/// fails has no clock edge: the caller stays silent and does not schedule.
#[must_use]
pub fn require_unmet(
    plan: &AlarmPlan,
    ctx: &EvalContext,
    extensions: &[InstalledExtension],
    profiles: &[Profile],
) -> bool {
    let Some(require) = plan.require.as_ref() else {
        return false;
    };
    if require.kind.is_none() {
        return false;
    }
    let matcher = Matcher::new(extensions);
    !Gates {
        ctx,
        matcher: &matcher,
        profiles,
    }
    .passes(Some(require), &[])
}

/// Whether a stopped plan may open a new episode.
///
/// A require signal or quota restarts only when that fact was observed and the
/// gate does not pass. A missing signal is not "the task is open": boot syncs
/// before a companion extension publishes, and treating the gap as a new episode was
/// starting the morning alarm. A require with an active window starts again
/// once that window has closed and the require is not met, including when the
/// signal is missing. The same window stays quiet. A stop with no require (a
/// schedule or a profile) restarts when it is no longer met.
/// `last_fired_unix_ms` is the stamp on the saved state. 0 has never fired.
#[must_use]
pub fn episode_may_restart(
    plan: &AlarmPlan,
    ctx: &EvalContext,
    extensions: &[InstalledExtension],
    profiles: &[Profile],
    last_fired_unix_ms: i64,
) -> bool {
    let Some(require) = plan.require.as_ref() else {
        return true;
    };
    if require.kind.is_none() {
        return true;
    }
    if active_window_closed_since(
        plan,
        last_fired_unix_ms,
        ctx.now_unix_ms,
        ctx.utc_offset_minutes,
    ) && require_unmet(plan, ctx, extensions, profiles)
    {
        return true;
    }
    require_observed(require, ctx) && require_unmet(plan, ctx, extensions, profiles)
}

/// Next opening of `plan.active_window` strictly after `now_unix_ms`.
///
/// Inside the window this is the opening after it closes. Outside, it is the
/// upcoming opening. A plan with no window returns 0.
#[must_use]
pub fn next_alarm_opening(plan: &AlarmPlan, now_unix_ms: i64, offset_minutes: i32) -> i64 {
    let Some(window) = plan.active_window.as_ref() else {
        return 0;
    };
    let earliest = if in_window(window, &at(now_unix_ms, offset_minutes)) {
        let end = next_outside(std::slice::from_ref(window), now_unix_ms, offset_minutes, 0);
        if end <= now_unix_ms {
            return 0;
        }
        end
    } else {
        now_unix_ms
    };
    let open = next_in_window(window, earliest, offset_minutes);
    if open <= now_unix_ms { 0 } else { open }
}

/// Whether `active_window` has closed since `last_fired_unix_ms`.
///
/// 0 has never fired, so the window has not closed on it. A plan with no
/// window has not closed either.
fn active_window_closed_since(
    plan: &AlarmPlan,
    last_fired_unix_ms: i64,
    now_unix_ms: i64,
    offset_minutes: i32,
) -> bool {
    if last_fired_unix_ms <= 0 || plan.active_window.is_none() {
        return false;
    }
    let opening = next_alarm_opening(plan, last_fired_unix_ms, offset_minutes);
    opening > 0 && opening <= now_unix_ms
}

fn require_observed(gate: &Gate, ctx: &EvalContext) -> bool {
    match gate.kind.as_ref() {
        Some(gate::Kind::Signal(signal)) => signal_observed(ctx, signal),
        Some(gate::Kind::Quota(_)) => !ctx.usage.is_empty(),
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            !list.gates.is_empty() && list.gates.iter().all(|child| require_observed(child, ctx))
        }
        Some(gate::Kind::Negate(inner)) => require_observed(inner, ctx),
        Some(_) | None => true,
    }
}

fn signal_observed(ctx: &EvalContext, signal: &SignalGate) -> bool {
    let now = ctx.now_unix_ms;
    ctx.signals.iter().any(|value| {
        value.extension_id == signal.extension_id
            && value.signal_id == signal.signal_id
            && value.key == signal.key
            && (value.expires_at_unix_ms == 0 || value.expires_at_unix_ms > now)
            && value.value.is_some()
    })
}

/// Whether `foreground_package` is one of [`AlarmPlan::quiet_while`].
///
/// An empty package matches nothing, including an empty key. Kind `app` is the
/// package name in `key`. This is a silence, not a disarm.
#[must_use]
pub fn quiet_match(plan: &AlarmPlan, foreground_package: &str) -> bool {
    if foreground_package.is_empty() {
        return false;
    }
    plan.quiet_while
        .iter()
        .any(|selector| app_open(selector, foreground_package))
}

fn app_open(selector: &SelectorRef, foreground_package: &str) -> bool {
    selector.kind == "app" && selector.key == foreground_package
}

/// Decides whether `plan` rings at `now_unix_ms`.
///
/// `condition_met` is the stop gate, already evaluated. False is not a snooze:
/// a dismissed ring leaves the plan armed, and the interval fires again.
/// `utc_offset_minutes` matches `EvalContext::utc_offset_minutes`.
///
/// `require_holding` is a set `require` that does not pass. `quiet` is a
/// `quiet_while` match on the foreground package. Either one is silent: the
/// plan stays armed, `last_fired_unix_ms` is kept, and `next_fire_unix_ms` is
/// 0. Those holds have no clock edge. The caller must not clear `last_fired`
/// to re-arm through them, or the alarm would ring the moment the hold ends.
///
/// Stop disarms and does not schedule. A schedule or profile stop still
/// re-arms when it clears. Silent from the active window means `now_unix_ms`
/// is outside `active_window`; `next_fire_unix_ms` is the next time a ring
/// would be allowed. Fire means the plan is armed, inside the window, not
/// held, and `now_unix_ms` is at least one interval after `last_fired_unix_ms`,
/// or this arming has never fired. `last_fired_unix_ms` becomes `now_unix_ms`.
/// Otherwise the plan waits, and a disarmed plan inside the window schedules
/// nothing.
#[must_use]
pub fn decide(
    plan: &AlarmPlan,
    now_unix_ms: i64,
    state: &AlarmState,
    condition_met: bool,
    utc_offset_minutes: i32,
    require_holding: bool,
    quiet: bool,
) -> AlarmDecision {
    if condition_met {
        return decision(
            AlarmOutcome::Stop,
            carry(plan, state, false, state.last_fired_unix_ms),
            0,
            None,
        );
    }
    if require_holding || quiet {
        return decision(
            AlarmOutcome::Silent,
            carry(plan, state, state.armed, state.last_fired_unix_ms),
            0,
            None,
        );
    }
    if outside(plan, now_unix_ms, utc_offset_minutes) {
        return decision(
            AlarmOutcome::Silent,
            carry(plan, state, state.armed, state.last_fired_unix_ms),
            next_allowed(plan, state, now_unix_ms, utc_offset_minutes),
            None,
        );
    }
    if due(state, plan.interval_ms, now_unix_ms) {
        return decision(
            AlarmOutcome::Fire,
            carry(plan, state, true, now_unix_ms),
            snap(
                plan,
                now_unix_ms.saturating_add(plan.interval_ms),
                utc_offset_minutes,
            ),
            plan.ring.clone(),
        );
    }
    let next = if state.armed && plan.interval_ms > 0 {
        next_allowed(plan, state, now_unix_ms, utc_offset_minutes)
    } else {
        0
    };
    decision(
        AlarmOutcome::Wait,
        carry(plan, state, state.armed, state.last_fired_unix_ms),
        next,
        None,
    )
}

fn outside(plan: &AlarmPlan, now_unix_ms: i64, utc_offset_minutes: i32) -> bool {
    plan.active_window
        .as_ref()
        .is_some_and(|window| !in_window(window, &at(now_unix_ms, utc_offset_minutes)))
}

fn due(state: &AlarmState, interval_ms: i64, now_unix_ms: i64) -> bool {
    state.armed
        && interval_ms > 0
        && (state.last_fired_unix_ms == 0
            || now_unix_ms >= state.last_fired_unix_ms.saturating_add(interval_ms))
}

/// Next instant a ring would be allowed if nothing else changes.
/// A disarmed plan, or a plan with no positive interval, reports the next
/// opening of the window (or `now_unix_ms` when there is no window).
fn next_allowed(
    plan: &AlarmPlan,
    state: &AlarmState,
    now_unix_ms: i64,
    offset_minutes: i32,
) -> i64 {
    let earliest = if state.armed && plan.interval_ms > 0 && state.last_fired_unix_ms > 0 {
        state
            .last_fired_unix_ms
            .saturating_add(plan.interval_ms)
            .max(now_unix_ms)
    } else {
        now_unix_ms
    };
    snap(plan, earliest, offset_minutes)
}

fn snap(plan: &AlarmPlan, earliest_unix_ms: i64, offset_minutes: i32) -> i64 {
    match plan.active_window.as_ref() {
        Some(window) => next_in_window(window, earliest_unix_ms, offset_minutes),
        None => earliest_unix_ms,
    }
}

fn next_outside(
    windows: &[WeeklyWindow],
    now_unix_ms: i64,
    offset_minutes: i32,
    day_starts_minute: i32,
) -> i64 {
    if windows.is_empty() {
        return 0;
    }
    let start = local_minutes(now_unix_ms, offset_minutes);
    for step in 1..=SEARCH_MINUTES {
        let unix_ms = unix_ms_from_local_minutes(start + step, offset_minutes);
        let ctx = at_with_day_start(unix_ms, offset_minutes, day_starts_minute);
        if windows.iter().all(|window| !in_window(window, &ctx)) {
            return unix_ms;
        }
    }
    0
}

fn profile_edge(
    profile: &Profile,
    now_unix_ms: i64,
    offset_minutes: i32,
    day_starts_minute: i32,
) -> i64 {
    if !profile.enabled || (profile.active.is_empty() && profile.auto_off_at_unix_ms == 0) {
        return 0;
    }
    let window_end = if profile.active.is_empty() {
        0
    } else {
        next_outside(
            &profile.active,
            now_unix_ms,
            offset_minutes,
            day_starts_minute,
        )
    };
    let auto_off = if profile.auto_off_at_unix_ms > now_unix_ms {
        profile.auto_off_at_unix_ms
    } else {
        0
    };
    match (window_end, auto_off) {
        (0, 0) => 0,
        (end, 0) | (0, end) => end,
        (end, auto) => end.min(auto),
    }
}

fn next_in_window(window: &WeeklyWindow, earliest_unix_ms: i64, offset_minutes: i32) -> i64 {
    if in_window(window, &at(earliest_unix_ms, offset_minutes)) {
        return earliest_unix_ms;
    }
    let start = local_minutes(earliest_unix_ms, offset_minutes);
    (1..=SEARCH_MINUTES)
        .map(|step| unix_ms_from_local_minutes(start + step, offset_minutes))
        .find(|&unix_ms| in_window(window, &at(unix_ms, offset_minutes)))
        .unwrap_or(0)
}

fn carry(plan: &AlarmPlan, state: &AlarmState, armed: bool, last_fired_unix_ms: i64) -> AlarmState {
    AlarmState {
        plan_id: if state.plan_id.is_empty() {
            plan.id.clone()
        } else {
            state.plan_id.clone()
        },
        armed,
        last_fired_unix_ms,
        disarmed: state.disarmed,
    }
}

/// The state an unlock-gated disarm leaves behind.
///
/// Unarmed with `last_fired_unix_ms` 0 and `disarmed` set, so the caller
/// schedules nothing and the plan does not fire on the next sync. Only saving
/// the plan again from the editor clears it: a met stop gate, a require, or a
/// quiet hold never sets `disarmed`, so they keep re-arming as before.
#[must_use]
pub fn disarm(plan_id: &str, state: &AlarmState) -> AlarmState {
    AlarmState {
        plan_id: if state.plan_id.is_empty() {
            plan_id.to_owned()
        } else {
            state.plan_id.clone()
        },
        armed: false,
        last_fired_unix_ms: 0,
        disarmed: true,
    }
}

fn decision(
    outcome: AlarmOutcome,
    state: AlarmState,
    next_fire_unix_ms: i64,
    ring: Option<AlarmRing>,
) -> AlarmDecision {
    AlarmDecision {
        outcome: outcome.into(),
        state: Some(state),
        next_fire_unix_ms,
        ring,
    }
}

fn at(now_unix_ms: i64, utc_offset_minutes: i32) -> EvalContext {
    at_with_day_start(now_unix_ms, utc_offset_minutes, 0)
}

fn at_with_day_start(
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    day_starts_minute: i32,
) -> EvalContext {
    EvalContext {
        now_unix_ms,
        utc_offset_minutes,
        day_starts_minute,
        ..EvalContext::default()
    }
}

fn local_minutes(unix_ms: i64, offset_minutes: i32) -> i64 {
    unix_ms.div_euclid(MINUTE_MS) + i64::from(offset_minutes)
}

fn unix_ms_from_local_minutes(local: i64, offset_minutes: i32) -> i64 {
    local
        .saturating_sub(i64::from(offset_minutes))
        .saturating_mul(MINUTE_MS)
}

#[cfg(test)]
#[path = "alarm/tests.rs"]
mod tests;
