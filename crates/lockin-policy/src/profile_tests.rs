use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, CalendarDateRange, Decision, EvalContext, Event, Flow, Profile, ResponseLadder,
    ResponseStep, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::gate::profile_active;
use crate::{evaluate, schedule_auto_off};

const APPS: &str = "lockin.builtin.apps";
const MINUTE_MS: i64 = 60_000;

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn hit(now: i64) -> Event {
    Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![app("com.x")],
            app_id: "com.x".into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn profile(enabled: bool) -> Profile {
    Profile {
        id: "focus".into(),
        enabled,
        ..Profile::default()
    }
}

fn rules(profile: Profile) -> PolicyBundle {
    PolicyBundle {
        profiles: vec![profile],
        flows: vec![Flow {
            id: "x".into(),
            enabled: true,
            profile_id: "focus".into(),
            selects: vec![app("com.x")],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn at(now: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    }
}

#[test]
fn auto_off_keeps_the_profile_until_the_deadline() {
    let started = 5_000;
    let mut focus = profile(true);
    let open = evaluate(&rules(focus.clone()), &at(started), &hit(started));
    assert_eq!(open.decision(), Decision::Block);
    assert_eq!(focus.auto_off_at_unix_ms, 0);

    schedule_auto_off(&mut focus, started, MINUTE_MS);
    let deadline = started + MINUTE_MS;
    assert_eq!(focus.auto_off_at_unix_ms, deadline);
    assert!(profile_active(&focus, &at(deadline - 1)));

    let held = evaluate(&rules(focus.clone()), &at(deadline - 1), &hit(deadline - 1));
    assert_eq!(held.decision(), Decision::Block);
    assert_eq!(held.flow_id, "x");

    assert!(!profile_active(&focus, &at(deadline)));
    let off = evaluate(&rules(focus), &at(deadline), &hit(deadline));
    assert_eq!(off.decision(), Decision::Allow);
    assert_eq!(off.flow_id, "");
}

#[test]
fn a_later_schedule_does_not_extend_the_profile() {
    let mut focus = profile(true);
    schedule_auto_off(&mut focus, 0, MINUTE_MS);
    schedule_auto_off(&mut focus, 1_000, 10 * MINUTE_MS);
    assert_eq!(focus.auto_off_at_unix_ms, MINUTE_MS);
}

#[test]
fn an_earlier_schedule_moves_the_deadline_forward() {
    let mut focus = profile(true);
    schedule_auto_off(&mut focus, 0, 10 * MINUTE_MS);
    schedule_auto_off(&mut focus, 0, MINUTE_MS);
    assert_eq!(focus.auto_off_at_unix_ms, MINUTE_MS);
}

#[test]
fn zero_span_does_not_set_a_deadline() {
    let mut focus = profile(true);
    schedule_auto_off(&mut focus, 1_000, 0);
    assert_eq!(focus.auto_off_at_unix_ms, 0);
    assert!(profile_active(&focus, &at(i64::MAX / 2)));
    let still = evaluate(&rules(focus), &at(8 * MINUTE_MS), &hit(8 * MINUTE_MS));
    assert_eq!(still.decision(), Decision::Block);
}

#[test]
fn a_disabled_profile_stays_inactive_before_the_deadline() {
    let mut focus = profile(false);
    schedule_auto_off(&mut focus, 0, MINUTE_MS);
    assert_eq!(focus.auto_off_at_unix_ms, MINUTE_MS);
    assert!(!profile_active(&focus, &at(0)));
    let skipped = evaluate(&rules(focus), &at(0), &hit(0));
    assert_eq!(skipped.decision(), Decision::Allow);
}

#[test]
fn a_span_that_cannot_pass_now_writes_nothing() {
    let mut focus = profile(true);
    schedule_auto_off(&mut focus, -1, MINUTE_MS);
    schedule_auto_off(&mut focus, i64::MAX, MINUTE_MS);
    assert_eq!(focus.auto_off_at_unix_ms, 0);
}

const DAY_MS: i64 = 86_400_000;
/// 2024-01-01 00:00:00 UTC.
const JAN1_2024_MS: i64 = 1_704_067_200_000;

fn dated(start: i32, end: i32) -> Profile {
    let mut focus = profile(true);
    focus.disabled_dates = vec![CalendarDateRange {
        start_yyyymmdd: start,
        end_yyyymmdd: end,
    }];
    focus
}

fn at_offset(now: i64, utc_offset_minutes: i32) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        utc_offset_minutes,
        ..EvalContext::default()
    }
}

fn noon(day_offset: i64) -> EvalContext {
    at(JAN1_2024_MS + day_offset * DAY_MS + 12 * 60 * MINUTE_MS)
}

#[test]
fn a_single_disabled_date_turns_the_profile_off_that_day() {
    let focus = dated(20_240_101, 0);
    assert!(!profile_active(&focus, &noon(0)));
    assert!(profile_active(&focus, &noon(-1)));
    assert!(profile_active(&focus, &noon(1)));
    let now = JAN1_2024_MS + 12 * 60 * MINUTE_MS;
    let off = evaluate(&rules(focus), &at(now), &hit(now));
    assert_eq!(off.decision(), Decision::Allow);
}

#[test]
fn an_inclusive_disabled_range_covers_the_ends_and_not_the_days_outside() {
    let focus = dated(20_231_231, 20_240_102);
    assert!(profile_active(&focus, &noon(-2)));
    assert!(!profile_active(&focus, &noon(-1)));
    assert!(!profile_active(&focus, &noon(0)));
    assert!(!profile_active(&focus, &noon(1)));
    assert!(profile_active(&focus, &noon(2)));
}

#[test]
fn a_date_outside_a_disabled_range_keeps_the_profile_active() {
    let focus = dated(20_240_101, 20_240_101);
    assert!(profile_active(&focus, &noon(-3)));
    assert!(profile_active(&focus, &noon(3)));
    assert!(!profile_active(&focus, &noon(0)));
}

#[test]
fn a_disabled_date_follows_the_local_day_across_midnight() {
    let jan1 = dated(20_240_101, 0);
    let dec31 = dated(20_231_231, 0);
    // 00:30 UTC on Jan 1 is still Dec 31 where the offset is UTC-1.
    let still_december = at_offset(JAN1_2024_MS + 30 * MINUTE_MS, -60);
    assert!(profile_active(&jan1, &still_december));
    assert!(!profile_active(&dec31, &still_december));
    // 23:30 UTC on Dec 31 is already Jan 1 where the offset is UTC+1.
    let already_january = at_offset(JAN1_2024_MS - 30 * MINUTE_MS, 60);
    assert!(!profile_active(&jan1, &already_january));
    assert!(profile_active(&dec31, &already_january));
}

#[test]
fn an_empty_disabled_date_list_leaves_the_profile_active() {
    let focus = profile(true);
    assert_eq!(focus.disabled_dates.len(), 0);
    assert!(profile_active(&focus, &noon(0)));
}

#[test]
fn a_malformed_disabled_date_does_not_turn_the_profile_off() {
    let mut focus = profile(true);
    focus.disabled_dates = vec![
        CalendarDateRange {
            start_yyyymmdd: 0,
            end_yyyymmdd: 20_240_101,
        },
        CalendarDateRange {
            start_yyyymmdd: -5,
            end_yyyymmdd: 0,
        },
    ];
    assert!(profile_active(&focus, &noon(0)));
}

#[test]
fn all_day_and_legacy_0_1439_profiles_follow_day_starts_minute() {
    use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
    use lockin_proto::policy::v1::{
        Gate, QuotaDirection, QuotaGate, QuotaMetric, QuotaWindow, UsageCounter, gate,
    };

    let mon_to_sat = vec![
        DayOfWeek::Monday.into(),
        DayOfWeek::Tuesday.into(),
        DayOfWeek::Wednesday.into(),
        DayOfWeek::Thursday.into(),
        DayOfWeek::Friday.into(),
        DayOfWeek::Saturday.into(),
    ];

    let explicit_all_day = Profile {
        id: "focus".into(),
        enabled: true,
        active: vec![WeeklyWindow {
            days: mon_to_sat.clone(),
            start_minute: 0,
            end_minute: 1440,
            all_day: true,
        }],
        ..Profile::default()
    };
    let legacy_0_1439 = Profile {
        id: "focus".into(),
        enabled: true,
        active: vec![WeeklyWindow {
            days: mon_to_sat,
            start_minute: 0,
            end_minute: 1439,
            all_day: false,
        }],
        ..Profile::default()
    };

    // 2024-01-01 00:00 UTC was a Monday. Use UTC-5 (-300) and 4:00 AM (240) day start.
    // Local instant helper: day_offset from Mon 2024-01-01 (0=Mon, -1=Sun, -2=Sat), hour, min.
    let local = |day_offset: i64, hour: i64, min: i64| -> EvalContext {
        let local_ms = JAN1_2024_MS + (day_offset * 1440 + hour * 60 + min) * MINUTE_MS;
        let utc_ms = local_ms + 300 * MINUTE_MS;
        EvalContext {
            now_unix_ms: utc_ms,
            utc_offset_minutes: -300,
            day_starts_minute: 240,
            ..EvalContext::default()
        }
    };

    for p in [&explicit_all_day, &legacy_0_1439] {
        // Saturday 23:59 (no 1-minute gap) and Sunday 00:01..03:59 are still Saturday's usage day.
        assert!(profile_active(p, &local(-2, 23, 59)));
        assert!(profile_active(p, &local(-1, 0, 1)));
        assert!(profile_active(p, &local(-1, 3, 59)));
        // Sunday 04:00..23:59 and Monday 00:00..03:59 are Sunday's usage day (off).
        assert!(!profile_active(p, &local(-1, 4, 0)));
        assert!(!profile_active(p, &local(-1, 23, 59)));
        assert!(!profile_active(p, &local(0, 0, 0)));
        assert!(!profile_active(p, &local(0, 0, 1)));
        assert!(!profile_active(p, &local(0, 3, 59)));
        // Monday 04:00 begins Monday's usage day (on).
        assert!(profile_active(p, &local(0, 4, 0)));
    }

    // End-to-end: Sunday accumulated 120m of Discord, Monday 00:01 must NOT block.
    let mut bundle = rules(legacy_0_1439);
    bundle.flows[0].gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: QuotaMetric::ForegroundMinutes.into(),
            window: QuotaWindow::Day.into(),
            limit: 90,
            direction: QuotaDirection::Reached.into(),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    let mut mon_0001 = local(0, 0, 1);
    mon_0001.usage = vec![UsageCounter {
        selector: Some(app("com.x")),
        foreground_ms_day: 120 * MINUTE_MS,
        ..UsageCounter::default()
    }];
    assert_eq!(
        evaluate(&bundle, &mon_0001, &hit(mon_0001.now_unix_ms)).decision(),
        Decision::Allow
    );

    // At Monday 04:00 with fresh usage (0m), still allowed; once 90m reached on Monday, blocked.
    let mut mon_0400 = local(0, 4, 0);
    assert_eq!(
        evaluate(&bundle, &mon_0400, &hit(mon_0400.now_unix_ms)).decision(),
        Decision::Allow
    );
    mon_0400.usage = mon_0001.usage.clone();
    assert_eq!(
        evaluate(&bundle, &mon_0400, &hit(mon_0400.now_unix_ms)).decision(),
        Decision::Block
    );
}

#[test]
fn a_disabled_date_follows_day_starts_minute_across_midnight() {
    // 2024-01-01 disabled, with 4:00 AM (240 min) day start in UTC.
    let jan1 = dated(20_240_101, 0);
    let at_utc = |hour: i64, min: i64| -> EvalContext {
        EvalContext {
            now_unix_ms: JAN1_2024_MS + (hour * 60 + min) * MINUTE_MS,
            utc_offset_minutes: 0,
            day_starts_minute: 240,
            ..EvalContext::default()
        }
    };
    // Jan 1 03:59 is still Dec 31's usage day -> profile stays active.
    assert!(profile_active(&jan1, &at_utc(3, 59)));
    // Jan 1 04:00 begins Jan 1's usage day -> profile is disabled.
    assert!(!profile_active(&jan1, &at_utc(4, 0)));
    // Jan 2 00:01..03:59 is still Jan 1's usage day -> profile stays disabled.
    assert!(!profile_active(&jan1, &at_utc(24, 1)));
    assert!(!profile_active(&jan1, &at_utc(27, 59)));
    // Jan 2 04:00 begins Jan 2's usage day -> profile turns back on.
    assert!(profile_active(&jan1, &at_utc(28, 0)));
}
