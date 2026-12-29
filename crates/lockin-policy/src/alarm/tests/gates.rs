use lockin_proto::alarm::v1::AlarmPlan;
use lockin_proto::common::v1::{DayOfWeek, Value, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{
    EvalContext, Gate, Profile, ProfileGate, QuotaDirection, QuotaGate, QuotaMetric, QuotaWindow,
    ScheduleGate, SignalGate, UsageCounter, gate,
};

use super::super::{condition_met, next_stop_clear_unix_ms, quiet_match, require_unmet};
use super::{FIVE_MINUTES, at_minute, plan, window};

fn signal_gate() -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "example.tasks".into(),
            signal_id: "done".into(),
            when_missing: false,
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn with_signal(on: bool) -> EvalContext {
    EvalContext {
        now_unix_ms: at_minute(0, 6 * 60),
        signals: vec![SignalValue {
            extension_id: "example.tasks".into(),
            signal_id: "done".into(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(on)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    }
}

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn opens_gate(key: &str) -> Gate {
    Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: QuotaMetric::Opens.into(),
            window: QuotaWindow::Day.into(),
            limit: 1,
            direction: QuotaDirection::Reached.into(),
            counted: vec![app(key)],
            ..QuotaGate::default()
        })),
        ..Gate::default()
    }
}

fn opened(key: &str, opens_day: i32) -> EvalContext {
    EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        usage: vec![UsageCounter {
            selector: Some(app(key)),
            opens_day,
            ..UsageCounter::default()
        }],
        ..EvalContext::default()
    }
}

#[test]
fn stop_gates_are_the_ones_rules_already_use() {
    let bare = plan(FIVE_MINUTES, None);
    assert!(!condition_met(&bare, &EvalContext::default(), &[], &[]));
    assert!(!condition_met(
        &AlarmPlan {
            stop: Some(Gate::default()),
            ..bare.clone()
        },
        &EvalContext::default(),
        &[],
        &[],
    ));

    let signaled = AlarmPlan {
        stop: Some(signal_gate()),
        ..bare.clone()
    };
    assert!(!condition_met(&signaled, &EvalContext::default(), &[], &[]));
    assert!(!condition_met(&signaled, &with_signal(false), &[], &[]));
    assert!(condition_met(&signaled, &with_signal(true), &[], &[]));

    let opens = AlarmPlan {
        stop: Some(opens_gate("app.example.one")),
        ..bare.clone()
    };
    assert!(!condition_met(
        &opens,
        &opened("app.example.one", 0),
        &[],
        &[]
    ));
    assert!(condition_met(
        &opens,
        &opened("app.example.one", 1),
        &[],
        &[]
    ));
    assert!(!condition_met(
        &opens,
        &opened("app.example.other", 1),
        &[],
        &[]
    ));

    let weekday_morning = AlarmPlan {
        stop: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![window(vec![DayOfWeek::Monday.into()], 6 * 60, 9 * 60)],
            })),
            ..Gate::default()
        }),
        ..bare
    };
    let monday_seven = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        ..EvalContext::default()
    };
    let monday_ten = EvalContext {
        now_unix_ms: at_minute(0, 10 * 60),
        ..EvalContext::default()
    };
    assert!(condition_met(&weekday_morning, &monday_seven, &[], &[]));
    assert!(!condition_met(&weekday_morning, &monday_ten, &[], &[]));
}

fn schedule_stop(windows: Vec<lockin_proto::common::v1::WeeklyWindow>) -> AlarmPlan {
    AlarmPlan {
        stop: Some(Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate { windows })),
            ..Gate::default()
        }),
        ..plan(FIVE_MINUTES, None)
    }
}

fn profile_stop(profile_id: &str) -> AlarmPlan {
    AlarmPlan {
        stop: Some(Gate {
            kind: Some(gate::Kind::Profile(ProfileGate {
                profile_id: profile_id.to_owned(),
            })),
            ..Gate::default()
        }),
        ..plan(FIVE_MINUTES, None)
    }
}

fn focus(active: Vec<lockin_proto::common::v1::WeeklyWindow>, auto_off_at_unix_ms: i64) -> Profile {
    Profile {
        id: "focus".into(),
        enabled: true,
        active,
        auto_off_at_unix_ms,
        ..Profile::default()
    }
}

#[test]
fn stop_clear_is_the_schedule_window_end() {
    let alarm = schedule_stop(vec![window(vec![DayOfWeek::Monday.into()], 6 * 60, 9 * 60)]);
    let monday_seven = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        ..EvalContext::default()
    };
    assert_eq!(
        next_stop_clear_unix_ms(&alarm, &monday_seven, &[]),
        at_minute(0, 9 * 60)
    );
    let ahead = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        utc_offset_minutes: 60,
        ..EvalContext::default()
    };
    assert_eq!(
        next_stop_clear_unix_ms(&alarm, &ahead, &[]),
        at_minute(0, 8 * 60)
    );
}

#[test]
fn stop_clear_is_the_profile_window_end() {
    let alarm = profile_stop("focus");
    let now = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        ..EvalContext::default()
    };
    let profile = focus(vec![window(vec![], 6 * 60, 9 * 60)], 0);
    assert_eq!(
        next_stop_clear_unix_ms(&alarm, &now, &[profile]),
        at_minute(0, 9 * 60)
    );
}

#[test]
fn stop_clear_is_the_auto_off_stamp() {
    let alarm = profile_stop("focus");
    let off = at_minute(0, 8 * 60) + 30_000;
    let now = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        ..EvalContext::default()
    };
    assert_eq!(
        next_stop_clear_unix_ms(&alarm, &now, &[focus(vec![], off)]),
        off
    );
}

#[test]
fn a_profile_with_no_edge_does_not_schedule_a_clear() {
    let alarm = profile_stop("focus");
    let now = EvalContext {
        now_unix_ms: at_minute(0, 7 * 60),
        ..EvalContext::default()
    };
    assert_eq!(
        next_stop_clear_unix_ms(&alarm, &now, &[focus(vec![], 0)]),
        0
    );
}

#[test]
fn an_unset_require_is_not_a_hold() {
    let bare = plan(FIVE_MINUTES, None);
    assert!(!require_unmet(&bare, &EvalContext::default(), &[], &[]));
    assert!(!require_unmet(
        &AlarmPlan {
            require: Some(Gate::default()),
            ..bare
        },
        &EvalContext::default(),
        &[],
        &[],
    ));
}

#[test]
fn a_signal_require_holds_until_the_signal_is_true() {
    let alarm = AlarmPlan {
        require: Some(signal_gate()),
        ..plan(FIVE_MINUTES, None)
    };
    assert!(require_unmet(&alarm, &EvalContext::default(), &[], &[]));
    assert!(require_unmet(&alarm, &with_signal(false), &[], &[]));
    assert!(!require_unmet(&alarm, &with_signal(true), &[], &[]));
}

#[test]
fn an_opens_quota_require_holds_until_the_app_was_opened() {
    let alarm = AlarmPlan {
        require: Some(opens_gate("app.example.one")),
        ..plan(FIVE_MINUTES, None)
    };
    assert!(require_unmet(
        &alarm,
        &opened("app.example.one", 0),
        &[],
        &[]
    ));
    assert!(!require_unmet(
        &alarm,
        &opened("app.example.one", 1),
        &[],
        &[]
    ));
    assert!(require_unmet(
        &alarm,
        &opened("app.example.other", 1),
        &[],
        &[]
    ));
}

#[test]
fn quiet_while_matches_only_the_foreground_package() {
    let alarm = AlarmPlan {
        quiet_while: vec![app("com.youtube")],
        ..plan(FIVE_MINUTES, None)
    };
    assert!(!quiet_match(&alarm, ""));
    assert!(!quiet_match(&alarm, "com.other"));
    assert!(quiet_match(&alarm, "com.youtube"));
    assert!(!quiet_match(&plan(FIVE_MINUTES, None), "com.youtube"));
}
