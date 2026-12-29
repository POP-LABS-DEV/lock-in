use lockin_proto::alarm::v1::{AlarmPlan, AlarmRing};
use lockin_proto::common::v1::{Comparison, ComparisonOp, DayOfWeek, Value, WeeklyWindow, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{
    AlarmAction, BlockAction, Decision, EvalContext, Event, Flow, Gate, GateList, PunishmentBranch,
    ResponseLadder, ResponseStep, ScheduleGate, SelectMode, SelectorHit, SignalGate, event, gate,
    response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{
    CompileInput, apply_alarm_op, classify_alarm, classify_flow, compile_policy, evaluate,
};

fn app_selector(pkg: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: pkg.to_owned(),
        ..SelectorRef::default()
    }
}

#[test]
fn alarm_sound_swap_and_volume_drop_are_edit_gated() {
    let current = AlarmPlan {
        id: "morning-prayer".to_owned(),
        interval_ms: 300_000,
        enabled: Some(true),
        ring: Some(AlarmRing {
            sound_id: "morning_bell".to_owned(),
            volume_percent: 90,
            ..AlarmRing::default()
        }),
        ..AlarmPlan::default()
    };
    let mut proposed = current.clone();
    proposed.ring.as_mut().unwrap().sound_id = "silent.mp3".to_owned();
    proposed.ring.as_mut().unwrap().volume_percent = 5;

    let classified = classify_alarm(Some(&current), proposed, true);
    assert_eq!(classified.pending.len(), 2);
    // Written plan keeps the protected sound & loud volume until challenge passes.
    let written_ring = classified.written.ring.as_ref().unwrap();
    assert_eq!(written_ring.sound_id, "morning_bell");
    assert_eq!(written_ring.volume_percent, 90);

    // Once approved, applying ops updates sound and volume.
    let mut approved = classified.written.clone();
    for draft in &classified.pending {
        apply_alarm_op(&mut approved, &draft.op);
    }
    let approved_ring = approved.ring.as_ref().unwrap();
    assert_eq!(approved_ring.sound_id, "silent.mp3");
    assert_eq!(approved_ring.volume_percent, 5);
}

#[test]
fn rule_alarm_action_sound_swap_is_edit_gated() {
    let make_flow = |sound: &str, volume: u32| Flow {
        id: "rule-alarm".to_owned(),
        enabled: true,
        select_mode: SelectMode::Listed.into(),
        selects: vec![app_selector("com.instagram.android")],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Alarm(AlarmAction {
                    sound_id: sound.to_owned(),
                    volume_percent: volume,
                    interval_ms: 300_000,
                    ..AlarmAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };

    let current = make_flow("morning_bell", 100);
    let proposed = make_flow("silent_hack", 100);
    let classified = classify_flow(Some(&current), proposed, true);
    assert!(!classified.pending.is_empty());
    let written_step = &classified.written.respond.as_ref().unwrap().steps[0];
    match written_step.action.as_ref() {
        Some(response_step::Action::Alarm(a)) => assert_eq!(a.sound_id, "morning_bell"),
        other => panic!("expected held alarm action, got {other:?}"),
    }
}

#[test]
fn cross_target_punishment_branch_blocks_target_b_when_companion_triggers() {
    let flow = Flow {
        id: "lychnikon-punish-social".to_owned(),
        title: "Morning Prayer Guard".to_owned(),
        enabled: true,
        select_mode: SelectMode::Listed.into(),
        gate: Some(Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
                signal_id: "morning_done".to_owned(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Eq.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::BoolValue(false)),
                    }),
                }),
                ..SignalGate::default()
            })),
            ..Gate::default()
        }),
        punishments: vec![PunishmentBranch {
            id: "p-social".to_owned(),
            title: "Block Social".to_owned(),
            match_detected_targets: false,
            targets: vec![app_selector("com.instagram.android")],
            active_minutes: 120,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..PunishmentBranch::default()
        }],
        ..Flow::default()
    };

    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };

    // Compiles cleanly without empty_ladder rejection.
    let compiled = compile_policy(&CompileInput::new(&bundle));
    assert!(
        compiled.flows[0]
            .diagnostics
            .iter()
            .all(|d| d.code != "not_executable"),
        "unexpected diagnostics: {:?}",
        compiled.flows[0].diagnostics
    );

    let now = 1_750_000_000_000_i64;
    let ctx = EvalContext {
        now_unix_ms: now,
        signals: vec![SignalValue {
            extension_id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
            signal_id: "morning_done".to_owned(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(false)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    };
    let open_ig = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: "com.instagram.android".to_owned(),
            selectors: vec![app_selector("com.instagram.android")],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };

    let verdict = evaluate(&bundle, &ctx, &open_ig);
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "lychnikon-punish-social");
    assert_eq!(verdict.lockout_until_unix_ms, now + 120 * 60_000);
}

#[test]
fn parallel_punishment_branches_return_secondary_steps_and_branch_lockouts() {
    let flow = Flow {
        id: "parallel-flow".to_owned(),
        title: "Parallel Guard".to_owned(),
        enabled: true,
        select_mode: SelectMode::Listed.into(),
        selects: vec![app_selector("com.instagram.android")],
        punishments: vec![
            PunishmentBranch {
                id: "p-block".to_owned(),
                title: "Block IG".to_owned(),
                match_detected_targets: true,
                active_minutes: 60,
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..PunishmentBranch::default()
            },
            PunishmentBranch {
                id: "p-alarm".to_owned(),
                title: "Ring Alarm".to_owned(),
                match_detected_targets: false,
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        notify_buddy: true,
                        action: Some(response_step::Action::Alarm(AlarmAction {
                            sound_id: "morning_bell".to_owned(),
                            volume_percent: 100,
                            interval_ms: 300_000,
                            ..AlarmAction::default()
                        })),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..PunishmentBranch::default()
            },
        ],
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let now = 1_750_000_000_000_i64;
    let ctx = EvalContext {
        now_unix_ms: now,
        ..EvalContext::default()
    };
    let open_ig = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: "com.instagram.android".to_owned(),
            selectors: vec![app_selector("com.instagram.android")],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let verdict = evaluate(&bundle, &ctx, &open_ig);
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.branch_id, "p-block");
    assert_eq!(verdict.secondary_steps.len(), 1);
    assert!(matches!(
        verdict.secondary_steps[0].action,
        Some(response_step::Action::Alarm(_))
    ));
    assert!(verdict.notify_buddy);
    assert_eq!(verdict.triggered_lockouts.len(), 1);
    assert_eq!(verdict.triggered_lockouts[0].branch_id, "p-block");
}

#[test]
fn signal_lockouts_proactively_latch_cross_target_branch_without_foreground_open() {
    let flow = Flow {
        id: "driving-lockout".to_owned(),
        enabled: true,
        gate: Some(Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "lock-in.extension.driving".to_owned(),
                signal_id: "over_limit_for_s".to_owned(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Ge.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::IntValue(15)),
                    }),
                }),
                ..SignalGate::default()
            })),
            ..Gate::default()
        }),
        punishments: vec![PunishmentBranch {
            id: "p-social".to_owned(),
            targets: vec![app_selector("com.discord")],
            active_days: 1,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..PunishmentBranch::default()
        }],
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let now = 1_750_000_000_000_i64;
    let ctx = EvalContext {
        now_unix_ms: now,
        signals: vec![SignalValue {
            extension_id: "lock-in.extension.driving".to_owned(),
            signal_id: "over_limit_for_s".to_owned(),
            value: Some(Value {
                kind: Some(value::Kind::IntValue(20)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    };
    let lockouts = crate::evaluate_signal_lockouts(&bundle, &ctx);
    assert_eq!(lockouts.len(), 1);
    assert_eq!(lockouts[0].flow_id, "driving-lockout");
    assert_eq!(lockouts[0].branch_id, "p-social");
    assert_eq!(lockouts[0].until_unix_ms, now + 24 * 60 * 60_000);
}

#[test]
fn alarm_from_rule_supports_punishment_branch_and_integer_signal() {
    let flow = Flow {
        id: "missed-prayer-alarm".to_owned(),
        title: "Missed Evening Alarm".to_owned(),
        enabled: true,
        gate: Some(Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
                signal_id: "evening_days_since_miss".to_owned(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Eq.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::IntValue(0)),
                    }),
                }),
                ..SignalGate::default()
            })),
            ..Gate::default()
        }),
        punishments: vec![PunishmentBranch {
            id: "p-alarm".to_owned(),
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Alarm(AlarmAction {
                        sound_id: "morning_bell".to_owned(),
                        volume_percent: 100,
                        interval_ms: 300_000,
                        ..AlarmAction::default()
                    })),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..PunishmentBranch::default()
        }],
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let ctx_missed = EvalContext {
        signals: vec![SignalValue {
            extension_id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
            signal_id: "evening_days_since_miss".to_owned(),
            value: Some(Value {
                kind: Some(value::Kind::IntValue(0)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    };
    assert_eq!(crate::plans_from_rules(&bundle, &ctx_missed).len(), 1);

    let ctx_ok = EvalContext {
        signals: vec![SignalValue {
            extension_id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
            signal_id: "evening_days_since_miss".to_owned(),
            value: Some(Value {
                kind: Some(value::Kind::IntValue(2)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    };
    assert_eq!(crate::plans_from_rules(&bundle, &ctx_ok).len(), 0);
}

#[test]
fn tightening_existing_punishment_branch_applies_immediately() {
    let make = |minutes: i32| Flow {
        id: "branch-edit".to_owned(),
        enabled: true,
        punishments: vec![PunishmentBranch {
            id: "p1".to_owned(),
            targets: vec![app_selector("com.discord")],
            active_minutes: minutes,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..PunishmentBranch::default()
        }],
        ..Flow::default()
    };
    let tighter = classify_flow(Some(&make(30)), make(120), true);
    assert_eq!(tighter.pending.len(), 0);
    let looser = classify_flow(Some(&make(120)), make(30), true);
    assert!(!looser.pending.is_empty());

    let current = make(30);
    let mut with_clear = make(120);
    // An unset Gate matches, so this explicit clear gate releases every lockout.
    with_clear.punishments[0].clear_gate = Some(Gate::default());
    let held = classify_flow(Some(&current), with_clear.clone(), true);
    assert_eq!(held.pending.len(), 1);
    assert_eq!(held.written.punishments, current.punishments);
    let mut no_clear = with_clear.clone();
    no_clear.punishments[0].clear_gate = None;
    assert!(
        classify_flow(Some(&with_clear), no_clear, true)
            .pending
            .is_empty()
    );
}

#[test]
fn evening_prayers_with_next_day_missed_penalty_single_flow_dag() {
    let ext = "lock-in.extension.chrisalexanderpop.lychnikon";
    let sig = |id: &str, op: ComparisonOp, val: value::Kind| Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: ext.to_owned(),
            signal_id: id.to_owned(),
            comparison: Some(Comparison {
                op: op.into(),
                operand: Some(Value { kind: Some(val) }),
            }),
            ..SignalGate::default()
        })),
        ..Gate::default()
    };

    let night_window = Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days: vec![
                    DayOfWeek::Monday.into(),
                    DayOfWeek::Tuesday.into(),
                    DayOfWeek::Wednesday.into(),
                    DayOfWeek::Thursday.into(),
                    DayOfWeek::Friday.into(),
                    DayOfWeek::Saturday.into(),
                    DayOfWeek::Sunday.into(),
                ],
                start_minute: 20 * 60,
                end_minute: 6 * 60,
                all_day: false,
            }],
            ..ScheduleGate::default()
        })),
        ..Gate::default()
    };
    let evening_incomplete = Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                sig(
                    "evening_enabled",
                    ComparisonOp::Eq,
                    value::Kind::BoolValue(true),
                ),
                sig(
                    "evening_done",
                    ComparisonOp::Eq,
                    value::Kind::BoolValue(false),
                ),
            ],
        })),
        ..Gate::default()
    };
    let missed_penalty_1d = Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                sig(
                    "evening_days_since_miss",
                    ComparisonOp::Ge,
                    value::Kind::IntValue(0),
                ),
                sig(
                    "evening_days_since_miss",
                    ComparisonOp::Lt,
                    value::Kind::IntValue(1),
                ),
            ],
        })),
        ..Gate::default()
    };
    let flow = Flow {
        id: "evening-prayers".to_owned(),
        title: "Evening Prayers".to_owned(),
        enabled: true,
        selects: vec![
            app_selector("com.discord"),
            app_selector("com.msob7y.namida"),
        ],
        gate: Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![
                    Gate {
                        kind: Some(gate::Kind::All(GateList {
                            gates: vec![night_window, evening_incomplete],
                        })),
                        ..Gate::default()
                    },
                    missed_penalty_1d,
                ],
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction {
                    dismiss: true,
                    ..BlockAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        flows: vec![flow],
        ..PolicyBundle::default()
    };
    let hit_discord = Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: "com.discord".to_owned(),
            selectors: vec![app_selector("com.discord")],
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let make_ctx = |hour_utc: i64, done: bool, days_since_miss: i64| EvalContext {
        // 2026-12-08 00:00:00 UTC + hour_utc
        now_unix_ms: 1_796_688_000_000 + hour_utc * 3_600_000,
        utc_offset_minutes: 0,
        signals: vec![
            SignalValue {
                extension_id: ext.to_owned(),
                signal_id: "evening_enabled".to_owned(),
                value: Some(Value {
                    kind: Some(value::Kind::BoolValue(true)),
                }),
                ..SignalValue::default()
            },
            SignalValue {
                extension_id: ext.to_owned(),
                signal_id: "evening_done".to_owned(),
                value: Some(Value {
                    kind: Some(value::Kind::BoolValue(done)),
                }),
                ..SignalValue::default()
            },
            SignalValue {
                extension_id: ext.to_owned(),
                signal_id: "evening_days_since_miss".to_owned(),
                value: Some(Value {
                    kind: Some(value::Kind::IntValue(days_since_miss)),
                }),
                ..SignalValue::default()
            },
        ],
        ..EvalContext::default()
    };

    // 1. 9 PM, evening prayers not done yet -> BLOCK
    assert_eq!(
        evaluate(&bundle, &make_ctx(21, false, -1), &hit_discord).decision(),
        Decision::Block
    );
    // 2. 9 PM, evening prayers completed -> ALLOW
    assert_eq!(
        evaluate(&bundle, &make_ctx(21, true, -1), &hit_discord).decision(),
        Decision::Allow
    );
    // 3. Next morning 10 AM (outside 8 PM–6 AM), missed last night (days_since_miss == 0) -> BLOCK
    assert_eq!(
        evaluate(&bundle, &make_ctx(10, false, 0), &hit_discord).decision(),
        Decision::Block
    );
    // 4. Next morning 10 AM, did NOT miss last night (days_since_miss == -1 or 1) -> ALLOW
    assert_eq!(
        evaluate(&bundle, &make_ctx(10, false, -1), &hit_discord).decision(),
        Decision::Allow
    );
    assert_eq!(
        evaluate(&bundle, &make_ctx(10, false, 1), &hit_discord).decision(),
        Decision::Allow
    );
}

#[test]
fn adding_or_branch_and_raising_missed_penalty_days_tighten_without_challenge() {
    let ext = "lock-in.extension.chrisalexanderpop.lychnikon";
    let sig = |id: &str, op: ComparisonOp, val: value::Kind| Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: ext.to_owned(),
            signal_id: id.to_owned(),
            comparison: Some(Comparison {
                op: op.into(),
                operand: Some(Value { kind: Some(val) }),
            }),
            ..SignalGate::default()
        })),
        ..Gate::default()
    };
    let night_and_incomplete = Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                Gate {
                    kind: Some(gate::Kind::Schedule(ScheduleGate {
                        windows: vec![WeeklyWindow {
                            days: vec![1, 2, 3, 4, 5, 6, 7],
                            start_minute: 20 * 60,
                            end_minute: 6 * 60,
                            all_day: false,
                        }],
                        ..ScheduleGate::default()
                    })),
                    ..Gate::default()
                },
                Gate {
                    kind: Some(gate::Kind::All(GateList {
                        gates: vec![
                            sig(
                                "evening_enabled",
                                ComparisonOp::Eq,
                                value::Kind::BoolValue(true),
                            ),
                            sig(
                                "evening_done",
                                ComparisonOp::Eq,
                                value::Kind::BoolValue(false),
                            ),
                        ],
                    })),
                    ..Gate::default()
                },
            ],
        })),
        ..Gate::default()
    };
    let missed = |days: i64| Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                sig(
                    "evening_days_since_miss",
                    ComparisonOp::Ge,
                    value::Kind::IntValue(0),
                ),
                sig(
                    "evening_days_since_miss",
                    ComparisonOp::Lt,
                    value::Kind::IntValue(days),
                ),
            ],
        })),
        ..Gate::default()
    };
    let base = Flow {
        id: "evening-prayers".to_owned(),
        enabled: true,
        selects: vec![app_selector("com.discord")],
        gate: Some(night_and_incomplete.clone()),
        ..Flow::default()
    };
    let with_missed_1d = Flow {
        gate: Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![night_and_incomplete.clone(), missed(1)],
            })),
            ..Gate::default()
        }),
        ..base.clone()
    };
    let with_missed_3d = Flow {
        gate: Some(Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![night_and_incomplete, missed(3)],
            })),
            ..Gate::default()
        }),
        ..base.clone()
    };

    // Wrapping existing ALL(...) in ANY(ALL(...), missed(1)) is strictly tighter -> 0 challenges.
    assert_eq!(
        classify_flow(Some(&base), with_missed_1d.clone(), true)
            .pending
            .len(),
        0
    );
    // Raising penalty days 1 -> 3 is strictly tighter -> 0 challenges.
    assert_eq!(
        classify_flow(Some(&with_missed_1d), with_missed_3d.clone(), true)
            .pending
            .len(),
        0
    );
    // Dropping penalty days 3 -> 1 is looser -> requires challenge.
    assert_eq!(
        classify_flow(Some(&with_missed_3d), with_missed_1d.clone(), true)
            .pending
            .len(),
        1
    );
    // Removing the OR branch ANY(A, B) -> A is looser -> requires challenge.
    assert_eq!(
        classify_flow(Some(&with_missed_1d), base, true)
            .pending
            .len(),
        1
    );
}
