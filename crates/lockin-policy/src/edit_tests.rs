#[path = "edit_browser_tests.rs"]
mod browser;

use super::*;
use lockin_proto::common::v1::{Comparison, ComparisonOp, DayOfWeek, Value, WeeklyWindow, value};
use lockin_proto::detect::v1::Category;
use lockin_proto::policy::v1::{
    AttemptScope, BlockAction, CooldownGate, DelayAction, GateList, LadderReset, LeavePolicy,
    MissingInput, MissingPolicy, QuotaDirection, QuotaGate, QuotaMetric, QuotaPool, QuotaWindow,
    ScheduleGate, SignalGate, StopMediaAction, TargetUniverse, UniverseDomain, WarnAction, gate,
    response_step,
};

fn app(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn rule() -> Flow {
    Flow {
        id: "rule".into(),
        enabled: true,
        select_mode: SelectMode::Listed.into(),
        ..Flow::default()
    }
}

fn window(start: i32, end: i32) -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days: vec![DayOfWeek::Monday.into()],
                start_minute: start,
                end_minute: end,
                all_day: false,
            }],
        })),
        ..Gate::default()
    }
}

fn signal() -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "lockin.builtin.web".into(),
            signal_id: "prayer".into(),
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn quota_gate() -> Gate {
    Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: i32::from(QuotaMetric::ForegroundMinutes),
            window: i32::from(QuotaWindow::Day),
            limit: 30,
            direction: i32::from(QuotaDirection::Reached),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    }
}

fn quota_pool(flow: &Flow) -> i32 {
    match flow.gate.as_ref().and_then(|gate| gate.kind.as_ref()) {
        Some(gate::Kind::Quota(quota)) => quota.pool,
        other => panic!("quota, got {other:?}"),
    }
}

fn saved(current: &Flow, proposed: Flow) -> Classified<Flow> {
    let expected = proposed.clone();
    let classified = classify_flow(Some(current), proposed, true);
    let mut restored = classified.written.clone();
    for draft in &classified.pending {
        apply_flow_op(&mut restored, &draft.op);
    }
    assert_eq!(restored, expected);
    classified
}

#[test]
fn adding_one_app_is_stored_and_removing_another_waits() {
    let mut current = rule();
    current.selects = vec![app("a"), app("b")];
    let mut proposed = current.clone();
    proposed.selects = vec![app("b"), app("c")];

    let classified = saved(&current, proposed);
    let keys: Vec<_> = classified
        .written
        .selects
        .iter()
        .map(|selector| selector.key.as_str())
        .collect();
    assert!(keys.contains(&"a"));
    assert!(keys.contains(&"c"));
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Stop blocking a.");
}

#[test]
fn a_rename_is_stored_beside_a_loosen() {
    let mut current = rule();
    current.title = "Old".into();
    let mut proposed = current.clone();
    proposed.title = "New".into();
    proposed.enabled = false;

    let classified = saved(&current, proposed);
    assert_eq!(classified.written.title, "New");
    assert!(classified.written.enabled);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].sentence, "Turn this rule off.");
}

fn keywords(words: &str) -> SelectorRef {
    let mut selector = SelectorRef {
        extension_id: "lockin.builtin.keyword".into(),
        kind: "keyword".into(),
        key: words.split('|').next().unwrap_or("").into(),
        label: "Keywords".into(),
        ..SelectorRef::default()
    };
    selector.params.insert("keywords".into(), words.into());
    selector
        .params
        .insert("scanScope".into(), "all_except_exempt".into());
    selector
}

#[test]
fn adding_a_keyword_keeps_one_list_and_writes_now() {
    let mut current = rule();
    current.selects = vec![keywords("porn|hentai")];
    let mut proposed = current.clone();
    proposed.selects = vec![keywords("porn|hentai|luscious")];

    let classified = saved(&current, proposed);
    assert!(classified.pending.is_empty());
    assert_eq!(classified.written.selects.len(), 1);
    assert_eq!(
        classified.written.selects[0]
            .params
            .get("keywords")
            .map(String::as_str),
        Some("porn|hentai|luscious")
    );
}

#[test]
fn removing_a_keyword_waits_and_keeps_the_old_list() {
    let mut current = rule();
    current.selects = vec![keywords("porn|hentai|luscious")];
    let mut proposed = current.clone();
    proposed.selects = vec![keywords("porn|hentai")];

    let classified = saved(&current, proposed);
    assert_eq!(classified.pending.len(), 2);
    assert_eq!(classified.pending[0].sentence, "Stop blocking luscious.");
    assert_eq!(classified.written.selects.len(), 1);
    assert_eq!(
        classified.written.selects[0]
            .params
            .get("keywords")
            .map(String::as_str),
        Some("porn|hentai|luscious")
    );
}

#[test]
fn duplicate_keyword_lists_merge_before_the_edit_is_classified() {
    let mut current = rule();
    current.selects = vec![keywords("porn|hentai"), keywords("porn|hentai|luscious")];
    let mut proposed = current.clone();
    proposed.selects = vec![keywords("porn|hentai|luscious")];

    let classified = classify_flow(Some(&current), proposed, true);
    assert!(classified.pending.is_empty());
    assert_eq!(classified.written.selects.len(), 1);
    assert_eq!(
        classified.written.selects[0]
            .params
            .get("keywords")
            .map(String::as_str),
        Some("porn|hentai|luscious")
    );
}

#[test]
fn raising_the_image_line_is_a_loosen() {
    let mut current = rule();
    current.falcons_line = Some(0.5);
    let mut proposed = current.clone();
    proposed.falcons_line = Some(0.8);

    let classified = saved(&current, proposed);
    assert_eq!(classified.written.falcons_line, Some(0.5));
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Raise the image line.");
}

#[test]
fn any_representable_increase_loosens_an_image_line() {
    let mut current = rule();
    current.falcons_line = Some(0.5);
    let mut proposed = current.clone();
    proposed.falcons_line = Some(f32::from_bits(0.5_f32.to_bits() + 1));
    let classified = saved(&current, proposed);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
}

#[test]
fn default_threshold_presence_changes_share_the_effective_score() {
    let mut current = rule();
    let mut proposed = current.clone();
    proposed.falcons_line = Some(0.5);
    proposed.five_class_line = Some(0.5);
    assert_eq!(saved(&current, proposed.clone()).pending.len(), 0);
    assert_eq!(saved(&proposed, current.clone()).pending.len(), 0);

    current.falcons_line = Some(0.4);
    current.five_class_line = Some(0.8);
    proposed.falcons_line = None;
    proposed.five_class_line = None;
    let classified = saved(&current, proposed);
    assert_eq!(classified.written.falcons_line, Some(0.4));
    assert!(classified.written.five_class_line.is_none());
    assert_eq!(classified.pending[0].op.field_path, "falcons_line");
}

#[test]
fn app_dependent_defaults_hold_a_threshold_change_that_can_weaken_either_app() {
    let default = |threshold| Category {
        id: "adult".into(),
        threshold,
        ..Category::default()
    };
    let categories = CategorySet {
        categories: vec![
            Category {
                app_whitelist: vec!["a".into()],
                ..default(0.8)
            },
            default(0.4),
            // This row cannot win because the preceding one has no app filters.
            default(0.95),
        ],
        ..CategorySet::default()
    };
    let inherited = rule();
    let override_at = |line| Flow {
        falcons_line: Some(line),
        ..inherited.clone()
    };
    let classify = |before: &Flow, after: Flow| {
        classify_flow_with_categories(Some(before), after, true, Some(&categories))
    };
    // Reset may raise 0.6 to 0.8 on app a; an override of 0.6 may raise 0.4 elsewhere.
    for edit in [
        classify(&override_at(0.6), inherited.clone()),
        classify(&inherited, override_at(0.6)),
    ] {
        assert_eq!(edit.pending.len(), 1);
        assert_eq!(edit.pending[0].kind, PendingKind::Loosen);
    }
    assert!(
        classify(&override_at(0.8), inherited.clone())
            .pending
            .is_empty()
    );
    assert_eq!(classify(&inherited, override_at(0.4)).pending.len(), 0);

    let filtered_only = CategorySet {
        categories: vec![categories.categories[0].clone()],
        ..CategorySet::default()
    };
    // When the only category can be filtered out, the built-in 0.50 is still possible.
    let edit = classify_flow_with_categories(
        Some(&inherited),
        override_at(0.6),
        true,
        Some(&filtered_only),
    );
    assert_eq!(edit.pending[0].kind, PendingKind::Loosen);
}

#[test]
fn enabling_a_flow_does_not_wait() {
    let mut current = rule();
    current.enabled = false;
    let mut proposed = current.clone();
    proposed.enabled = true;

    let classified = classify_flow(Some(&current), proposed, true);
    assert_eq!(classified.pending.len(), 0);
    assert!(classified.written.enabled);
}

#[test]
fn flipping_select_mode_is_not_called_a_loosen() {
    let mut current = rule();
    current.selects = vec![app("a")];
    let mut proposed = current.clone();
    proposed.select_mode = SelectMode::AllExceptListed.into();
    proposed.selects = vec![app("b")];

    let classified = saved(&current, proposed);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert!(
        !classified.pending[0]
            .sentence
            .to_lowercase()
            .contains("loos")
    );
    assert_eq!(
        classified.written.select_mode,
        i32::from(SelectMode::Listed)
    );
    assert_eq!(classified.written.selects.len(), 1);
}

#[test]
fn setting_missing_input_on_an_existing_flow_does_not_commit() {
    let current = rule();
    let mut proposed = current.clone();
    proposed.missing_input = Some(MissingInput {
        policy: i32::from(MissingPolicy::HoldAffected),
        ..MissingInput::default()
    });

    let classified = saved(&current, proposed);
    assert!(classified.written.missing_input.is_none());
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert_eq!(classified.pending[0].op.field_path, "missing_input");
}

#[test]
fn setting_a_universe_on_an_existing_flow_does_not_commit() {
    let current = rule();
    let mut proposed = current.clone();
    proposed.universe = Some(TargetUniverse {
        domain: i32::from(UniverseDomain::InstalledApps),
        ..TargetUniverse::default()
    });

    let classified = saved(&current, proposed);
    assert!(classified.written.universe.is_none());
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert_eq!(classified.pending[0].op.field_path, "universe");
}

#[test]
fn setting_a_quota_pool_on_an_existing_quota_does_not_commit() {
    let mut current = rule();
    current.gate = Some(quota_gate());
    let mut proposed = current.clone();
    if let Some(gate::Kind::Quota(quota)) =
        proposed.gate.as_mut().and_then(|gate| gate.kind.as_mut())
    {
        quota.pool = i32::from(QuotaPool::PerTarget);
    }

    let classified = saved(&current, proposed);
    assert_eq!(
        quota_pool(&classified.written),
        i32::from(QuotaPool::Unspecified)
    );
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert_eq!(classified.pending[0].op.field_path, "gate.quota.pool");
}

#[test]
fn setting_count_scope_follow_or_leave_on_an_existing_flow_does_not_commit() {
    let mut current = rule();
    current.respond = Some(ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Delay(DelayAction {
                seconds: 30,
                ..DelayAction::default()
            })),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    });

    let mut counted = current.clone();
    counted.respond.as_mut().unwrap().count_scope = i32::from(AttemptScope::PerTarget);
    let classified = saved(&current, counted);
    assert_eq!(
        classified.written.respond.as_ref().unwrap().count_scope,
        i32::from(AttemptScope::Unspecified)
    );
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);

    let mut followed = current.clone();
    followed.respond.as_mut().unwrap().steps[0].follow = "next".into();
    let classified = saved(&current, followed);
    assert_eq!(
        classified.written.respond.as_ref().unwrap().steps[0].follow,
        ""
    );
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);

    let mut left = current.clone();
    if let Some(response_step::Action::Delay(delay)) =
        left.respond.as_mut().unwrap().steps[0].action.as_mut()
    {
        delay.leave = i32::from(LeavePolicy::Keep);
    }
    let classified = saved(&current, left);
    let written_leave = match classified.written.respond.as_ref().unwrap().steps[0]
        .action
        .as_ref()
    {
        Some(response_step::Action::Delay(delay)) => delay.leave,
        other => panic!("delay, got {other:?}"),
    };
    assert_eq!(written_leave, i32::from(LeavePolicy::Unspecified));
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
}

#[test]
fn a_save_that_skips_new_enforcement_fields_keeps_their_bytes() {
    let mut current = rule();
    current.gate = Some(quota_gate());
    let mut proposed = current.clone();
    proposed.title = "Renamed".into();

    let classified = classify_flow(Some(&current), proposed, true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written.title, "Renamed");
    assert_eq!(classified.written.missing_input, current.missing_input);
    assert_eq!(classified.written.universe, current.universe);
    assert!(classified.written.missing_input.is_none());
    assert!(classified.written.universe.is_none());
    assert_eq!(quota_pool(&classified.written), 0);
    assert_eq!(
        classified
            .written
            .respond
            .as_ref()
            .map(|ladder| ladder.count_scope)
            .unwrap_or(0),
        0
    );
}

#[test]
fn replacing_a_schedule_with_a_signal_leaves_the_tighter_bool_stored() {
    let mut current = rule();
    current.gate = Some(window(9 * 60, 17 * 60));
    let mut proposed = current.clone();
    proposed.gate = Some(signal());

    let classified = saved(&current, proposed);
    assert_eq!(classified.written.gate, current.gate);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert!(
        !classified.pending[0]
            .sentence
            .to_lowercase()
            .contains("loos")
    );
}

#[test]
fn an_off_flow_writes_every_field_while_gated() {
    let mut current = rule();
    current.enabled = false;
    current.gate = Some(window(9 * 60, 17 * 60));
    current.falcons_line = Some(0.5);
    let mut proposed = current.clone();
    proposed.gate = Some(window(9 * 60, 15 * 60));
    proposed.falcons_line = Some(0.9);
    proposed.title = "Night contract".into();

    let classified = classify_flow(Some(&current), proposed.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, proposed);
}

#[test]
fn shrinking_a_schedule_is_a_loosen() {
    let mut current = rule();
    current.gate = Some(window(9 * 60, 17 * 60));
    let mut proposed = current.clone();
    proposed.gate = Some(window(9 * 60, 15 * 60));

    let classified = saved(&current, proposed);
    assert_eq!(classified.written.gate, current.gate);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(
        classified.pending[0].sentence,
        "Shorten when this rule applies."
    );
}

#[test]
fn an_easier_alarm_stop_is_a_loosen() {
    let current = AlarmPlan {
        id: "wake".into(),
        stop: Some(window(9 * 60, 12 * 60)),
        ..AlarmPlan::default()
    };
    let mut proposed = current.clone();
    proposed.stop = Some(window(9 * 60, 17 * 60));

    let classified = classify_alarm(Some(&current), proposed.clone(), true);
    assert_eq!(classified.written.stop, current.stop);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(
        classified.pending[0].sentence,
        "Make this alarm easier to stop."
    );
    apply_alarm_op(&mut classified.written.clone(), &classified.pending[0].op);
    let mut restored = classified.written.clone();
    apply_alarm_op(&mut restored, &classified.pending[0].op);
    assert_eq!(restored.stop, proposed.stop);
}

#[test]
fn turning_an_alarm_off_waits_and_on_writes() {
    let current = AlarmPlan {
        id: "wake".into(),
        ..AlarmPlan::default()
    };
    let mut off = current.clone();
    off.enabled = Some(false);

    let classified = classify_alarm(Some(&current), off.clone(), true);
    assert!(classified.written.enabled.is_none());
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Turn this alarm off.");
    let mut applied = classified.written.clone();
    apply_alarm_op(&mut applied, &classified.pending[0].op);
    assert_eq!(applied.enabled, Some(false));

    let mut on = off.clone();
    on.enabled = Some(true);
    let turned_on = classify_alarm(Some(&off), on, true);
    assert_eq!(turned_on.pending.len(), 0);
    assert_eq!(turned_on.written.enabled, Some(true));

    let ungated = classify_alarm(Some(&current), off, false);
    assert_eq!(ungated.written.enabled, Some(false));
    assert_eq!(ungated.pending.len(), 0);
}

#[test]
fn two_loosens_are_two_items() {
    let mut current = rule();
    current.selects = vec![app("a"), app("b")];
    let mut proposed = current.clone();
    proposed.selects.clear();

    let classified = saved(&current, proposed);
    assert_eq!(classified.pending.len(), 2);
    assert!(
        classified
            .pending
            .iter()
            .all(|item| item.kind == PendingKind::Loosen)
    );
}

#[test]
fn rank_off_stores_the_whole_save() {
    let current = rule();
    let mut proposed = current.clone();
    proposed.enabled = false;
    proposed.title = "New".into();
    proposed.falcons_line = Some(0.9);

    let classified = classify_flow(Some(&current), proposed.clone(), false);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, proposed);
}

#[test]
fn a_shorter_night_waits_and_a_longer_one_does_not() {
    let current = NightPlan {
        id: "sleep".into(),
        enabled: true,
        lights_out_minute: 23 * 60,
        wake_minute: 7 * 60,
        ..NightPlan::default()
    };
    let mut shorter = current.clone();
    shorter.wake_minute = 6 * 60;
    let classified = classify_night(Some(&current), shorter, true);
    assert_eq!(classified.written.wake_minute, 7 * 60);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Shorten the night.");

    let mut longer = current.clone();
    longer.wake_minute = 8 * 60;
    let classified = classify_night(Some(&current), longer.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written.wake_minute, longer.wake_minute);
}

#[test]
fn an_off_night_writes_every_field_while_gated() {
    let current = NightPlan {
        id: "sleep".into(),
        enabled: false,
        lights_out_minute: 23 * 60,
        wake_minute: 7 * 60,
        ..NightPlan::default()
    };
    let mut later = current.clone();
    later.lights_out_minute = 0;
    later.wake_minute = 8 * 60;
    let classified = classify_night(Some(&current), later.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, later);
}

#[test]
fn an_off_alarm_writes_every_field_while_gated() {
    let current = AlarmPlan {
        id: "wake".into(),
        enabled: Some(false),
        stop: Some(window(9 * 60, 12 * 60)),
        ..AlarmPlan::default()
    };
    let mut easier = current.clone();
    easier.stop = Some(window(9 * 60, 17 * 60));
    let classified = classify_alarm(Some(&current), easier.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, easier);
}

#[test]
fn repairing_legacy_stop_media_to_close_with_stop_media_is_tighter() {
    let mut current = rule();
    current.respond = Some(ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::StopMedia(StopMediaAction {
                abandon_focus: true,
                ..StopMediaAction::default()
            })),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    });

    let mut repaired = current.clone();
    repaired.respond = Some(ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Block(BlockAction {
                dismiss: true,
                stop_media: true,
                abandon_audio_focus: true,
                ..BlockAction::default()
            })),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    });
    let classified = saved(&current, repaired.clone());
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written.respond, repaired.respond);

    // Dropping dismiss, stop_media, or abandon_audio_focus still waits behind the gate.
    for weakened_block in [
        BlockAction {
            dismiss: false,
            stop_media: true,
            abandon_audio_focus: true,
            ..BlockAction::default()
        },
        BlockAction {
            dismiss: true,
            stop_media: false,
            abandon_audio_focus: false,
            ..BlockAction::default()
        },
        BlockAction {
            dismiss: true,
            stop_media: true,
            abandon_audio_focus: false,
            ..BlockAction::default()
        },
    ] {
        let mut weakened = current.clone();
        weakened.respond = Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(weakened_block)),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        });
        let result = saved(&current, weakened);
        assert_eq!(result.pending.len(), 1);
    }
}

#[test]
fn an_off_profile_writes_every_field_while_gated() {
    let current = Profile {
        id: "focus".into(),
        enabled: false,
        title: "Focus".into(),
        active: vec![monday(9 * 60, 17 * 60)],
        ..Profile::default()
    };
    let mut narrow = current.clone();
    narrow.active = vec![monday(9 * 60, 12 * 60)];
    narrow.title = "Deep".into();
    let classified = Classified::for_profile(Some(&current), narrow.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, narrow);
}

#[test]
fn turning_installs_back_on_waits_and_turning_them_off_does_not() {
    let current = AndroidProtections {
        freeze_installs: true,
        ..AndroidProtections::default()
    };
    let mut proposed = current.clone();
    proposed.freeze_installs = false;
    let classified = classify_android("level", &current, proposed, true);
    assert!(classified.written.freeze_installs);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].sentence, "Allow new installs.");

    let on = AndroidProtections {
        freeze_installs: true,
        ..AndroidProtections::default()
    };
    let classified = classify_android("level", &AndroidProtections::default(), on.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert!(classified.written.freeze_installs);
}

#[test]
fn adding_an_open_app_is_a_loosen_and_removing_one_applies_now() {
    let add = classify_open_app(
        "com.instagram.android",
        "Instagram",
        OpenAppChange::AddUser,
        true,
    );
    assert!(!add.apply_now);
    assert_eq!(add.draft.kind, PendingKind::Loosen);
    assert_eq!(add.draft.sentence, "Leave Instagram open.");
    assert_eq!(add.draft.op.entity, "apps");
    assert_eq!(add.draft.op.field_path, USER_OPEN_APPS);

    let remove = classify_open_app(
        "com.instagram.android",
        "Instagram",
        OpenAppChange::RemoveUser,
        true,
    );
    assert!(remove.apply_now);

    let restore = classify_open_app(
        "com.rbc.mobile.android",
        "RBC",
        OpenAppChange::RestoreDefault,
        true,
    );
    assert!(!restore.apply_now);
    assert_eq!(restore.draft.op.field_path, DISMISSED_OPEN_APPS);

    let dismiss = classify_open_app(
        "com.rbc.mobile.android",
        "RBC",
        OpenAppChange::DismissDefault,
        true,
    );
    assert!(dismiss.apply_now);

    let ungated = classify_open_app(
        "com.instagram.android",
        "Instagram",
        OpenAppChange::AddUser,
        false,
    );
    assert!(ungated.apply_now);
}

fn warn_ladder() -> ResponseLadder {
    ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Warn(WarnAction {})),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    }
}

fn round_trip(current: &Flow, proposed: Flow) -> Classified<Flow> {
    let expected = proposed.respond.clone();
    let classified = classify_flow(Some(current), proposed, true);
    let mut restored = classified.written.clone();
    for draft in &classified.pending {
        apply_flow_op(&mut restored, &draft.op);
    }
    assert_eq!(restored.respond, expected);
    classified
}

#[test]
fn an_implicit_or_empty_ladder_cannot_weaken_without_a_challenge() {
    let current = rule();
    let mut warning = current.clone();
    warning.respond = Some(warn_ladder());
    let classified = round_trip(&current, warning);
    assert!(classified.written.respond.is_none());
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Weaken the response.");

    let mut empty = rule();
    empty.respond = Some(ResponseLadder::default());
    let mut from_empty = empty.clone();
    from_empty.respond = Some(warn_ladder());
    let classified = round_trip(&empty, from_empty);
    assert!(
        classified
            .written
            .respond
            .as_ref()
            .is_some_and(|ladder| ladder.steps.is_empty())
    );
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);

    let mut cleared = empty.clone();
    cleared.respond = None;
    let classified = classify_flow(Some(&empty), cleared, true);
    assert_eq!(classified.pending.len(), 0);

    let mut stored_empty = rule();
    stored_empty.respond = Some(ResponseLadder::default());
    let classified = classify_flow(Some(&rule()), stored_empty, true);
    assert_eq!(classified.pending.len(), 0);
}

#[test]
fn a_not_wrap_and_new_any_child_is_reverted() {
    let schedule = window(10 * 60, 12 * 60);
    let quota = Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            limit: 7,
            direction: i32::from(QuotaDirection::NotReached),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    };
    let mut current = rule();
    current.id = "rule-nested".into();
    current.gate = Some(all_of(vec![schedule.clone(), quota.clone()]));

    let mut proposed = current.clone();
    proposed.gate = Some(all_of(vec![
        schedule.clone(),
        Gate {
            kind: Some(gate::Kind::Negate(Box::new(quota.clone()))),
            ..Gate::default()
        },
        Gate {
            kind: Some(gate::Kind::Any(GateList {
                gates: vec![Gate::default()],
            })),
            ..Gate::default()
        },
    ]));
    let classified = classify_flow(Some(&current), proposed, true);
    assert_eq!(classified.written.gate, current.gate);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Unclassified);
    assert_eq!(
        classified.pending[0].sentence,
        "Replace when this rule applies."
    );

    let mut redundant = current.clone();
    redundant.gate = Some(all_of(vec![
        schedule.clone(),
        quota.clone(),
        window(10 * 60, 13 * 60),
    ]));
    let classified = classify_flow(Some(&current), redundant.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written, redundant);

    let extras = [
        Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: i32::from(QuotaMetric::ForegroundMinutes),
                window: i32::from(QuotaWindow::Day),
                limit: 25,
                direction: i32::from(QuotaDirection::Reached),
                ..QuotaGate::default()
            })),
            ..Gate::default()
        },
        Gate {
            kind: Some(gate::Kind::Cooldown(CooldownGate {
                use_minutes: 25,
                wait_minutes: 10,
                ..CooldownGate::default()
            })),
            ..Gate::default()
        },
    ];
    for extra in extras {
        let mut proposed = current.clone();
        proposed.gate = Some(all_of(vec![schedule.clone(), quota.clone(), extra]));
        let classified = classify_flow(Some(&current), proposed, true);
        assert_eq!(classified.written.gate, current.gate);
        assert_eq!(classified.pending.len(), 1);
        assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
        assert_eq!(
            classified.pending[0].sentence,
            "Ease when this rule applies."
        );
    }

    let fresh = classify_flow(None, current.clone(), true);
    assert_eq!(fresh.pending.len(), 0);
    assert_eq!(fresh.written, current);
}

#[test]
fn an_author_proposal_that_adds_a_child_is_challenged() {
    let schedule = window(9 * 60, 17 * 60);
    let quota = Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            limit: 7,
            direction: i32::from(QuotaDirection::NotReached),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    };
    let mut current = rule();
    current.id = "example-hours".into();
    current.title = "example.com is a warning".into();
    current.example = "keep this".into();
    current.gate = Some(all_of(vec![schedule.clone(), quota.clone()]));
    let stored = current.gate.as_ref().expect("stored gate").encode_to_vec();

    let mut proposed = current.clone();
    proposed.gate = Some(all_of(vec![schedule, quota, window(10 * 60, 13 * 60)]));
    let classified = classify_flow(Some(&current), proposed, true);
    assert_eq!(
        classified
            .written
            .gate
            .as_ref()
            .expect("written gate")
            .encode_to_vec(),
        stored
    );
    assert_eq!(classified.written.example, "keep this");
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(
        classified.pending[0].sentence,
        "Ease when this rule applies."
    );
}

#[test]
fn removing_explicit_days_from_a_schedule_means_every_day() {
    let mut current = rule();
    current.gate = Some(window(20 * 60, 6 * 60));
    let mut proposed = current.clone();
    let Some(gate::Kind::Schedule(schedule)) = proposed.gate.as_mut().unwrap().kind.as_mut() else {
        unreachable!();
    };
    schedule.windows[0].days.clear();
    let tighter = classify_flow(Some(&current), proposed.clone(), true);
    assert_eq!(tighter.pending.len(), 0);
    let looser = classify_flow(Some(&proposed), current, true);
    assert_eq!(looser.pending.len(), 1);
    assert_eq!(looser.written.gate, proposed.gate);
}

#[test]
fn negating_a_signal_does_not_make_a_mixed_threshold_and_missing_change_safe() {
    let negate_signal = |threshold: f64, when_missing| Gate {
        kind: Some(gate::Kind::Negate(Box::new(Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                signal_id: "days_since_miss".into(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Lt.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::DoubleValue(threshold)),
                    }),
                }),
                when_missing,
                ..SignalGate::default()
            })),
            ..Gate::default()
        }))),
        ..Gate::default()
    };
    let mut current = rule();
    current.gate = Some(negate_signal(1.0, true));
    for threshold in [3.0, f64::NAN] {
        let mut proposed = current.clone();
        proposed.gate = Some(negate_signal(threshold, false));
        let classified = classify_flow(Some(&current), proposed, true);
        assert_eq!(classified.pending.len(), 1);
        assert_eq!(classified.written.gate, current.gate);
    }
}

fn all_of(gates: Vec<Gate>) -> Gate {
    Gate {
        kind: Some(gate::Kind::All(GateList { gates })),
        ..Gate::default()
    }
}

fn default_block(follow: &str) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        follow: follow.into(),
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

fn assert_ladder_waits(current: &Flow, proposed: Flow) {
    let classified = classify_flow(Some(current), proposed.clone(), true);
    let waits = classified
        .pending
        .iter()
        .any(|item| item.kind == PendingKind::Unclassified);
    assert_eq!(
        (&classified.written.respond, waits),
        (&current.respond, true)
    );
    let mut restored = classified.written.clone();
    for draft in &classified.pending {
        apply_flow_op(&mut restored, &draft.op);
    }
    assert_eq!(restored.respond, proposed.respond);
}

#[test]
fn a_missing_respond_does_not_commit_count_scope_or_follow() {
    let current = rule();
    let mut proposed = current.clone();
    proposed.respond = Some(ResponseLadder {
        count_scope: i32::from(AttemptScope::PerTarget),
        steps: vec![default_block("next")],
        ..ResponseLadder::default()
    });
    assert_ladder_waits(&current, proposed);
}

#[test]
fn an_empty_respond_does_not_commit_follow() {
    let mut current = rule();
    current.respond = Some(ResponseLadder::default());
    let mut proposed = current.clone();
    proposed.respond = Some(ResponseLadder {
        steps: vec![default_block("next")],
        ..ResponseLadder::default()
    });
    assert_ladder_waits(&current, proposed);
}

#[test]
fn deleting_a_ladder_does_not_drop_count_scope() {
    let mut current = rule();
    current.respond = Some(ResponseLadder {
        count_scope: i32::from(AttemptScope::PerTarget),
        steps: vec![default_block("")],
        ..ResponseLadder::default()
    });
    let mut proposed = current.clone();
    proposed.respond = None;
    assert_ladder_waits(&current, proposed);
}

#[test]
fn an_empty_ladder_reset_minutes_change_does_not_commit() {
    let mut current = rule();
    current.respond = Some(ResponseLadder {
        reset: i32::from(LadderReset::Rolling),
        reset_minutes: 120,
        ..ResponseLadder::default()
    });
    let mut proposed = current.clone();
    proposed.respond.as_mut().unwrap().reset_minutes = 10;
    assert_ladder_waits(&current, proposed);
}

#[test]
fn replacing_a_delay_keep_with_the_implicit_block_does_not_commit() {
    let mut current = rule();
    current.respond = Some(ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Delay(DelayAction {
                seconds: 30,
                leave: i32::from(LeavePolicy::Keep),
            })),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    });
    let mut proposed = current.clone();
    proposed.respond = Some(ResponseLadder {
        steps: vec![crate::ladder::implicit_block()],
        ..ResponseLadder::default()
    });
    assert_ladder_waits(&current, proposed);
}

fn block_with(block: BlockAction) -> ResponseLadder {
    ResponseLadder {
        steps: vec![ResponseStep {
            from_attempt: 1,
            action: Some(response_step::Action::Block(block)),
            ..ResponseStep::default()
        }],
        ..ResponseLadder::default()
    }
}

fn written_block(classified: &Classified<Flow>) -> &BlockAction {
    match classified
        .written
        .respond
        .as_ref()
        .and_then(|ladder| ladder.steps.first())
        .and_then(|step| step.action.as_ref())
    {
        Some(response_step::Action::Block(block)) => block,
        other => panic!("block step, got {other:?}"),
    }
}

#[test]
fn enabling_block_media_flags_applies_and_clearing_them_waits() {
    let mut current = rule();
    current.respond = Some(block_with(BlockAction::default()));

    let mut tighter = current.clone();
    if let Some(response_step::Action::Block(block)) =
        tighter.respond.as_mut().unwrap().steps[0].action.as_mut()
    {
        block.stop_media = true;
        block.abandon_audio_focus = true;
        block.disable_notifications = true;
    }
    let classified = classify_flow(Some(&current), tighter.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert!(written_block(&classified).stop_media);
    assert!(written_block(&classified).abandon_audio_focus);
    assert!(written_block(&classified).disable_notifications);

    let mut looser = tighter.clone();
    if let Some(response_step::Action::Block(block)) =
        looser.respond.as_mut().unwrap().steps[0].action.as_mut()
    {
        block.stop_media = false;
        block.abandon_audio_focus = false;
        block.disable_notifications = false;
    }
    let classified = saved(&tighter, looser);
    assert!(written_block(&classified).stop_media);
    assert!(written_block(&classified).abandon_audio_focus);
    assert!(written_block(&classified).disable_notifications);
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Weaken the response.");
}

fn monday(start: i32, end: i32) -> WeeklyWindow {
    WeeklyWindow {
        days: vec![DayOfWeek::Monday.into()],
        start_minute: start,
        end_minute: end,
        all_day: false,
    }
}

#[test]
fn turning_a_profile_off_or_narrowing_it_waits() {
    let current = Profile {
        id: "focus".into(),
        enabled: true,
        title: "Focus".into(),
        ..Profile::default()
    };
    let mut off = current.clone();
    off.enabled = false;
    off.title = "Deep".into();
    let classified = Classified::for_profile(Some(&current), off.clone(), true);
    assert!(classified.written.enabled);
    assert_eq!(classified.written.title, "Deep");
    assert_eq!(classified.pending.len(), 1);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.pending[0].sentence, "Turn this profile off.");
    let mut applied = classified.written.clone();
    classified.pending[0].apply_profile(&mut applied);
    assert!(!applied.enabled);
    assert_eq!(applied.title, "Deep");

    let mut narrow = current.clone();
    narrow.active = vec![monday(9 * 60, 12 * 60)];
    let classified = Classified::for_profile(Some(&current), narrow, true);
    assert_eq!(classified.written.active, Vec::new());
    assert_eq!(
        classified.pending[0].sentence,
        "Narrow when this profile is on."
    );

    let mut wider = current.clone();
    wider.active = vec![monday(9 * 60, 17 * 60)];
    let short = Profile {
        active: vec![monday(9 * 60, 12 * 60)],
        ..current.clone()
    };
    let classified = Classified::for_profile(Some(&short), wider.clone(), true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written.active, wider.active);

    let mut sooner = current.clone();
    sooner.auto_off_at_unix_ms = 50;
    let classified = Classified::for_profile(Some(&current), sooner, true);
    assert_eq!(classified.written.auto_off_at_unix_ms, 0);
    assert_eq!(
        classified.pending[0].sentence,
        "Turn this profile off sooner."
    );

    let armed = Profile {
        auto_off_at_unix_ms: 50,
        ..current.clone()
    };
    let mut cleared = armed.clone();
    cleared.auto_off_at_unix_ms = 0;
    let classified = Classified::for_profile(Some(&armed), cleared, true);
    assert_eq!(classified.pending.len(), 0);
    assert_eq!(classified.written.auto_off_at_unix_ms, 0);

    let classified = Classified::for_profile(Some(&current), off, false);
    assert_eq!(classified.pending.len(), 0);
    assert!(!classified.written.enabled);

    let classified = Classified::for_profile(None, current, true);
    assert_eq!(classified.pending.len(), 0);
    assert!(classified.written.enabled);
}

#[test]
fn turning_off_browser_vpn_block_waits_and_turning_it_on_writes() {
    let current = NetworkProtections {
        block_browser_vpn_extensions: true,
        ..NetworkProtections::default()
    };
    let loosened = classify_network("device-lock", &current, NetworkProtections::default(), true);
    assert_eq!(loosened.pending.len(), 1);
    assert!(loosened.written.block_browser_vpn_extensions);
    assert_eq!(
        loosened.pending[0].sentence,
        "Allow browser VPN extensions."
    );

    let tightened = classify_network(
        "device-lock",
        &NetworkProtections::default(),
        NetworkProtections {
            block_browser_vpn_extensions: true,
            ..NetworkProtections::default()
        },
        true,
    );
    assert!(tightened.pending.is_empty());
    assert!(tightened.written.block_browser_vpn_extensions);
}
