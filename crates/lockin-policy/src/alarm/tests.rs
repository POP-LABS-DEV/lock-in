use lockin_proto::alarm::v1::{
    AlarmOutcome, AlarmPlan, AlarmPlans, AlarmRing, AlarmState, AlarmStates,
};
use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
use lockin_proto::policy::v1::EvalContext;

use super::{MINUTE_MS, active_window_closed_since, decide, disarm, next_alarm_opening};
use crate::gate::in_window;

#[path = "tests/gates.rs"]
mod gates;

/// 2024-01-01 00:00 UTC, a Monday.
const MONDAY: i64 = 1_704_067_200_000;
const FIVE_MINUTES: i64 = 5 * MINUTE_MS;

fn at_minute(day: i64, minute_of_day: i64) -> i64 {
    MONDAY + (day * 1_440 + minute_of_day) * MINUTE_MS
}

fn ring() -> AlarmRing {
    AlarmRing {
        sound_id: "bell".into(),
        title: "Still going".into(),
        body: "The stop condition has not passed.".into(),
        ..AlarmRing::default()
    }
}

fn plan(interval_ms: i64, active_window: Option<WeeklyWindow>) -> AlarmPlan {
    AlarmPlan {
        id: "alarm-1".into(),
        interval_ms,
        active_window,
        ring: Some(ring()),
        ..AlarmPlan::default()
    }
}

fn armed(last_fired_unix_ms: i64) -> AlarmState {
    AlarmState {
        plan_id: "alarm-1".into(),
        armed: true,
        last_fired_unix_ms,
        ..AlarmState::default()
    }
}

fn window(days: Vec<i32>, start_minute: i32, end_minute: i32) -> WeeklyWindow {
    WeeklyWindow {
        days,
        start_minute,
        end_minute,
        all_day: false,
    }
}

fn mornings() -> WeeklyWindow {
    window(vec![], 6 * 60, 9 * 60)
}

#[test]
fn meeting_the_condition_disarms_until_the_plan_is_armed_again() {
    let alarm = plan(FIVE_MINUTES, None);
    let now = at_minute(0, 7 * 60);
    let fired = decide(&alarm, now, &armed(0), false, 0, false, false);
    assert_eq!(fired.outcome(), AlarmOutcome::Fire);

    let stopped = decide(
        &alarm,
        now,
        fired.state.as_ref().expect("state"),
        true,
        0,
        false,
        false,
    );
    assert_eq!(stopped.outcome(), AlarmOutcome::Stop);
    let disarmed = stopped.state.expect("state");
    assert!(!disarmed.armed);
    assert_eq!(disarmed.last_fired_unix_ms, now);
    assert_eq!(stopped.next_fire_unix_ms, 0);
    assert!(stopped.ring.is_none());

    let quiet = decide(
        &alarm,
        now + FIVE_MINUTES,
        &disarmed,
        false,
        0,
        false,
        false,
    );
    assert_eq!(quiet.outcome(), AlarmOutcome::Wait);
    assert_eq!(quiet.next_fire_unix_ms, 0);
    assert_ne!(quiet.outcome(), AlarmOutcome::Fire);

    let mut restarted = disarmed;
    restarted.armed = true;
    restarted.last_fired_unix_ms = 0;
    let again = decide(
        &alarm,
        now + FIVE_MINUTES,
        &restarted,
        false,
        0,
        false,
        false,
    );
    assert_eq!(again.outcome(), AlarmOutcome::Fire);
}

#[test]
fn missing_the_condition_rings_again_when_the_interval_elapses() {
    let alarm = plan(FIVE_MINUTES, None);
    let now = at_minute(0, 7 * 60);
    let first = decide(&alarm, now, &armed(0), false, 0, false, false);
    assert_eq!(first.outcome(), AlarmOutcome::Fire);
    let state = first.state.expect("state");
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, now);
    assert_eq!(first.ring, alarm.ring);
    assert_eq!(first.next_fire_unix_ms, now + FIVE_MINUTES);

    let early = decide(
        &alarm,
        now + FIVE_MINUTES - 1,
        &state,
        false,
        0,
        false,
        false,
    );
    assert_eq!(early.outcome(), AlarmOutcome::Wait);
    assert_eq!(early.next_fire_unix_ms, now + FIVE_MINUTES);
    assert!(early.state.expect("state").armed);

    let again = decide(&alarm, now + FIVE_MINUTES, &state, false, 0, false, false);
    assert_eq!(again.outcome(), AlarmOutcome::Fire);
    assert_eq!(
        again.state.expect("state").last_fired_unix_ms,
        now + FIVE_MINUTES
    );
}

#[test]
fn outside_the_window_stays_silent_until_a_ring_is_allowed() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let five_am = at_minute(0, 5 * 60);
    let silent = decide(&alarm, five_am, &armed(0), false, 0, false, false);
    assert_eq!(silent.outcome(), AlarmOutcome::Silent);
    assert_eq!(silent.next_fire_unix_ms, at_minute(0, 6 * 60));
    assert!(silent.ring.is_none());
    assert!(silent.state.as_ref().expect("state").armed);

    let opened = decide(
        &alarm,
        silent.next_fire_unix_ms,
        silent.state.as_ref().expect("state"),
        false,
        0,
        false,
        false,
    );
    assert_eq!(opened.outcome(), AlarmOutcome::Fire);
    assert_eq!(
        opened.state.expect("state").last_fired_unix_ms,
        at_minute(0, 6 * 60)
    );
}

#[test]
fn the_window_end_is_exclusive_and_a_late_ring_waits_for_the_next_opening() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let nine = at_minute(0, 9 * 60);
    let closed = decide(&alarm, nine, &armed(0), false, 0, false, false);
    assert_eq!(closed.outcome(), AlarmOutcome::Silent);
    assert_eq!(closed.next_fire_unix_ms, at_minute(1, 6 * 60));

    let late = at_minute(0, 8 * 60 + 57);
    let fired = decide(&alarm, late, &armed(0), false, 0, false, false);
    assert_eq!(fired.outcome(), AlarmOutcome::Fire);
    assert_eq!(fired.next_fire_unix_ms, at_minute(1, 6 * 60));
    let next = decide(
        &alarm,
        fired.next_fire_unix_ms,
        fired.state.as_ref().expect("state"),
        false,
        0,
        false,
        false,
    );
    assert_eq!(next.outcome(), AlarmOutcome::Fire);
}

#[test]
fn the_interval_still_applies_when_the_window_opens() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let last = at_minute(0, 5 * 60 + 58);
    let state = armed(last);
    let before = decide(
        &alarm,
        at_minute(0, 5 * 60 + 59),
        &state,
        false,
        0,
        false,
        false,
    );
    assert_eq!(before.outcome(), AlarmOutcome::Silent);
    assert_eq!(before.next_fire_unix_ms, last + FIVE_MINUTES);

    let open = decide(&alarm, at_minute(0, 6 * 60), &state, false, 0, false, false);
    assert_eq!(open.outcome(), AlarmOutcome::Wait);
    assert_eq!(open.next_fire_unix_ms, last + FIVE_MINUTES);

    let due = decide(&alarm, last + FIVE_MINUTES, &state, false, 0, false, false);
    assert_eq!(due.outcome(), AlarmOutcome::Fire);
}

#[test]
fn one_millisecond_before_the_window_does_not_ring() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let open = at_minute(0, 6 * 60);
    let almost = decide(&alarm, open - 1, &armed(0), false, 0, false, false);
    assert_eq!(almost.outcome(), AlarmOutcome::Silent);
    assert_eq!(almost.next_fire_unix_ms, open);
}

#[test]
fn a_plan_with_no_window_can_ring_at_any_local_time() {
    let alarm = plan(FIVE_MINUTES, None);
    let fired = decide(
        &alarm,
        at_minute(0, 3 * 60),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    assert_eq!(fired.outcome(), AlarmOutcome::Fire);
    assert_eq!(fired.next_fire_unix_ms, at_minute(0, 3 * 60) + FIVE_MINUTES);
}

#[test]
fn a_non_positive_interval_does_not_fire() {
    let now = at_minute(0, 7 * 60);
    for interval in [0, -1] {
        let decision = decide(
            &plan(interval, None),
            now,
            &armed(0),
            false,
            0,
            false,
            false,
        );
        assert_eq!(decision.outcome(), AlarmOutcome::Wait);
        assert_eq!(decision.next_fire_unix_ms, 0);
        assert!(decision.state.expect("state").armed);
    }
}

#[test]
fn stop_wins_outside_the_window() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let stopped = decide(
        &alarm,
        at_minute(0, 4 * 60),
        &armed(0),
        true,
        0,
        false,
        false,
    );
    assert_eq!(stopped.outcome(), AlarmOutcome::Stop);
    assert!(!stopped.state.expect("state").armed);
    assert_eq!(stopped.next_fire_unix_ms, 0);
}

#[test]
fn a_disarmed_plan_inside_the_window_does_not_schedule() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let state = AlarmState {
        armed: false,
        ..armed(0)
    };
    let waiting = decide(&alarm, at_minute(0, 7 * 60), &state, false, 0, false, false);
    assert_eq!(waiting.outcome(), AlarmOutcome::Wait);
    assert_eq!(waiting.next_fire_unix_ms, 0);
}

#[test]
fn a_disarmed_plan_outside_the_window_reports_the_next_opening() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let state = AlarmState {
        armed: false,
        ..armed(at_minute(0, 7 * 60))
    };
    let silent = decide(
        &alarm,
        at_minute(0, 12 * 60),
        &state,
        false,
        0,
        false,
        false,
    );
    assert_eq!(silent.outcome(), AlarmOutcome::Silent);
    assert_eq!(silent.next_fire_unix_ms, at_minute(1, 6 * 60));
    assert!(!silent.state.expect("state").armed);
}

#[test]
fn an_empty_plan_id_is_filled_from_the_plan() {
    let alarm = plan(FIVE_MINUTES, None);
    let fired = decide(
        &alarm,
        at_minute(0, 7 * 60),
        &AlarmState {
            armed: true,
            ..AlarmState::default()
        },
        false,
        0,
        false,
        false,
    );
    assert_eq!(fired.state.expect("state").plan_id, "alarm-1");
}

#[test]
fn utc_offset_moves_the_local_window() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let offset = 60;
    // 04:30 UTC is 05:30 at UTC+1, still before the 06:00 local window.
    let four_thirty_utc = at_minute(0, 4 * 60 + 30);
    let silent = decide(
        &alarm,
        four_thirty_utc,
        &armed(0),
        false,
        offset,
        false,
        false,
    );
    assert_eq!(silent.outcome(), AlarmOutcome::Silent);
    assert_eq!(silent.next_fire_unix_ms, at_minute(0, 5 * 60));

    // 05:30 UTC is 06:30 local, inside the window.
    let five_thirty_utc = at_minute(0, 5 * 60 + 30);
    let fired = decide(
        &alarm,
        five_thirty_utc,
        &armed(0),
        false,
        offset,
        false,
        false,
    );
    assert_eq!(fired.outcome(), AlarmOutcome::Fire);
}

#[test]
fn an_overnight_window_belongs_to_the_day_it_starts() {
    let alarm = plan(
        FIVE_MINUTES,
        Some(window(vec![DayOfWeek::Monday.into()], 23 * 60, 7 * 60)),
    );
    let sunday_night = at_minute(-1, 23 * 60 + 30);
    let waiting = decide(&alarm, sunday_night, &armed(0), false, 0, false, false);
    assert_eq!(waiting.outcome(), AlarmOutcome::Silent);
    assert_eq!(waiting.next_fire_unix_ms, at_minute(0, 23 * 60));

    let monday_night = decide(
        &alarm,
        at_minute(0, 23 * 60 + 30),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    assert_eq!(monday_night.outcome(), AlarmOutcome::Fire);

    let tuesday_early = decide(
        &alarm,
        at_minute(1, 6 * 60 + 30),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    assert_eq!(tuesday_early.outcome(), AlarmOutcome::Fire);

    let tuesday_morning = decide(
        &alarm,
        at_minute(1, 7 * 60),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    assert_eq!(tuesday_morning.outcome(), AlarmOutcome::Silent);
    assert_eq!(tuesday_morning.next_fire_unix_ms, at_minute(7, 23 * 60));
}

#[test]
fn plans_and_states_are_lists() {
    let plans = AlarmPlans {
        plans: vec![
            plan(FIVE_MINUTES, None),
            plan(FIVE_MINUTES, Some(mornings())),
        ],
    };
    let states = AlarmStates {
        states: vec![armed(0)],
    };
    assert_eq!(plans.plans.len(), 2);
    assert_eq!(states.states.len(), 1);
}

#[test]
fn the_next_opening_matches_the_schedule_gate() {
    let samples = [
        window(vec![DayOfWeek::Monday.into()], 23 * 60, 7 * 60),
        mornings(),
        window(
            vec![DayOfWeek::Wednesday.into(), DayOfWeek::Sunday.into()],
            0,
            30,
        ),
    ];
    for offset in [0, 90, -8 * 60] {
        for active in &samples {
            for step in (0..8 * 1_440).step_by(17) {
                let now = at_minute(0, 0) + i64::from(step) * MINUTE_MS + 15_000;
                let next = super::next_in_window(active, now, offset);
                let ctx = |at_unix_ms| EvalContext {
                    now_unix_ms: at_unix_ms,
                    utc_offset_minutes: offset,
                    ..EvalContext::default()
                };
                if in_window(active, &ctx(now)) {
                    assert_eq!(next, now);
                } else {
                    assert!(next > now);
                    assert!(in_window(active, &ctx(next)));
                    let previous = next - MINUTE_MS;
                    if previous >= now {
                        assert!(!in_window(active, &ctx(previous)));
                    }
                }
            }
        }
    }
}

#[test]
fn a_window_that_never_opens_does_not_schedule() {
    let nowhere = window(vec![DayOfWeek::Unspecified.into()], 6 * 60, 9 * 60);
    assert_eq!(super::next_in_window(&nowhere, at_minute(0, 0), 0), 0);
    let alarm = plan(FIVE_MINUTES, Some(nowhere));
    let silent = decide(
        &alarm,
        at_minute(0, 7 * 60),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    assert_eq!(silent.outcome(), AlarmOutcome::Silent);
    assert_eq!(silent.next_fire_unix_ms, 0);
}

#[test]
fn an_unmet_require_stays_silent_and_keeps_the_last_fire() {
    let alarm = plan(FIVE_MINUTES, None);
    let fired_at = at_minute(0, 7 * 60);
    let state = armed(fired_at);
    let held = decide(
        &alarm,
        fired_at + FIVE_MINUTES,
        &state,
        false,
        0,
        true,
        false,
    );
    assert_eq!(held.outcome(), AlarmOutcome::Silent);
    assert_eq!(held.next_fire_unix_ms, 0);
    assert!(held.ring.is_none());
    let kept = held.state.expect("state");
    assert!(kept.armed);
    assert_eq!(kept.last_fired_unix_ms, fired_at);
}

#[test]
fn a_quiet_app_stays_silent_and_keeps_the_last_fire() {
    let alarm = plan(FIVE_MINUTES, None);
    let fired_at = at_minute(0, 7 * 60);
    let state = armed(fired_at);
    let held = decide(&alarm, fired_at + 1, &state, false, 0, false, true);
    assert_eq!(held.outcome(), AlarmOutcome::Silent);
    assert_eq!(held.next_fire_unix_ms, 0);
    let kept = held.state.expect("state");
    assert!(kept.armed);
    assert_eq!(kept.last_fired_unix_ms, fired_at);
}

#[test]
fn a_met_stop_still_disarms_while_a_hold_is_also_set() {
    let alarm = plan(FIVE_MINUTES, None);
    let now = at_minute(0, 7 * 60);
    let stopped = decide(&alarm, now, &armed(now), true, 0, true, true);
    assert_eq!(stopped.outcome(), AlarmOutcome::Stop);
    assert!(!stopped.state.expect("state").armed);
    assert_eq!(stopped.next_fire_unix_ms, 0);
}

#[test]
fn an_unlock_disarm_is_sticky_and_clears_the_last_fire() {
    let alarm = plan(FIVE_MINUTES, None);
    let fired = decide(
        &alarm,
        at_minute(0, 7 * 60),
        &armed(0),
        false,
        0,
        false,
        false,
    );
    let state = fired.state.as_ref().expect("state");
    assert!(state.armed);

    let off = disarm("alarm-1", state);
    assert!(off.disarmed);
    assert!(!off.armed);
    assert_eq!(off.last_fired_unix_ms, 0);
    assert_eq!(off.plan_id, "alarm-1");

    // A met stop, a require, or a quiet hold carries the disarm, so none of
    // them can resurrect it.
    for (met, require, quiet) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let decided = decide(&alarm, at_minute(0, 7 * 60), &off, met, 0, require, quiet);
        assert!(
            decided.state.as_ref().expect("state").disarmed,
            "met {met} require {require} quiet {quiet} cleared the disarm"
        );
    }
}

#[test]
fn a_stop_or_a_hold_never_sets_a_disarm() {
    let alarm = plan(FIVE_MINUTES, None);
    let off = disarm("alarm-1", &armed(0));
    let met = decide(
        &alarm,
        at_minute(0, 7 * 60),
        &armed(0),
        true,
        0,
        false,
        false,
    );
    assert!(!met.state.as_ref().expect("state").disarmed);
    let quiet = decide(
        &alarm,
        at_minute(0, 7 * 60),
        &armed(0),
        false,
        0,
        false,
        true,
    );
    assert!(!quiet.state.as_ref().expect("state").disarmed);
    assert!(off.disarmed);
}

#[test]
fn the_next_opening_is_tomorrow_while_the_window_is_open() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    assert_eq!(
        next_alarm_opening(&alarm, at_minute(0, 7 * 60), 0),
        at_minute(1, 6 * 60)
    );
    assert_eq!(
        next_alarm_opening(&alarm, at_minute(0, 4 * 60), 0),
        at_minute(0, 6 * 60)
    );
    assert_eq!(
        next_alarm_opening(&alarm, at_minute(0, 10 * 60), 0),
        at_minute(1, 6 * 60)
    );
}

#[test]
fn a_window_has_closed_once_its_next_opening_is_reached() {
    let alarm = plan(FIVE_MINUTES, Some(mornings()));
    let fired = at_minute(0, 7 * 60);
    assert!(!active_window_closed_since(
        &alarm,
        fired,
        at_minute(0, 8 * 60),
        0
    ));
    assert!(active_window_closed_since(
        &alarm,
        fired,
        at_minute(1, 6 * 60),
        0
    ));
    assert!(!active_window_closed_since(
        &alarm,
        0,
        at_minute(1, 6 * 60),
        0
    ));
}
