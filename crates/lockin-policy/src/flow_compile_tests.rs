use lockin_proto::common::v1::{
    Comparison, ComparisonOp, DayOfWeek, DeviceList, DeviceScope, Value, ValueType, WeeklyWindow,
    device_scope, value,
};
use lockin_proto::extension::v1::{
    ExtensionManifest, SelectorMatch, SelectorRef, SelectorSpec, SignalSpec,
};
use lockin_proto::policy::v1::{
    BlockAction, CompiledFlow, DelayAction, DisplayFilterAction, Flow, Gate, GateList, Profile,
    QuotaGate, QuotaPool, QuotaWindow, RedirectAction, ReflectAction, ResponseLadder, ResponseStep,
    ScheduleGate, SelectMode, SignalGate, TargetUniverse, UniverseDomain, WarnAction,
    WhyPromptAction, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use super::{CompileInput, compile_policy};

fn bundle(flows: Vec<Flow>, profiles: Vec<Profile>) -> PolicyBundle {
    PolicyBundle {
        revision: 4,
        flows,
        profiles,
        ..PolicyBundle::default()
    }
}

fn block(node_id: &str) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        node_id: node_id.to_owned(),
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

fn rule(id: &str, steps: Vec<ResponseStep>) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        respond: Some(ResponseLadder {
            steps,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn schedule(days: Vec<i32>, start: i32, end: i32) -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days,
                start_minute: start,
                end_minute: end,
                all_day: false,
            }],
        })),
        ..Gate::default()
    }
}

fn only(ids: &[&str]) -> Option<DeviceScope> {
    Some(DeviceScope {
        kind: Some(device_scope::Kind::Only(DeviceList {
            device_ids: ids.iter().map(|id| (*id).to_owned()).collect(),
        })),
    })
}

fn run(flow: Flow, new_edit: bool) -> (Flow, CompiledFlow) {
    let saved = flow.clone();
    let bundle = bundle(vec![flow], Vec::new());
    let mut input = CompileInput::new(&bundle);
    input.new_edit = new_edit;
    let mut compiled = compile_policy(&input);
    assert_eq!(bundle.flows[0], saved);
    (saved, compiled.flows.pop().expect("one flow"))
}

fn executable(flow: &CompiledFlow) -> bool {
    !flow
        .diagnostics
        .iter()
        .any(|diag| diag.code == "not_executable")
}

fn code<'a>(flow: &'a CompiledFlow, code: &str) -> Option<&'a str> {
    flow.diagnostics
        .iter()
        .find(|diag| diag.code == code)
        .map(|diag| diag.detail.as_str())
}

#[test]
fn an_unknown_fact_stays_unknown_through_not() {
    let mut flow = rule("prayer", vec![block("block")]);
    flow.gate = Some(Gate {
        node_id: "not".into(),
        kind: Some(gate::Kind::Negate(Box::new(Gate {
            node_id: "fact".into(),
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "test.provider".into(),
                signal_id: "nope".into(),
                when_missing: true,
                ..SignalGate::default()
            })),
            ..Gate::default()
        }))),
        ..Gate::default()
    });
    let (saved, compiled) = run(flow, false);
    let fact = compiled
        .diagnostics
        .iter()
        .find(|diag| diag.node_id == "fact")
        .expect("fact diagnostic");
    assert_eq!(fact.code, "unknown");
    assert!(fact.detail.contains("not false or zero"));
    let negated = compiled
        .diagnostics
        .iter()
        .find(|diag| diag.node_id == "not")
        .expect("not diagnostic");
    assert_eq!(negated.detail, "not of unknown is unknown");
    let legacy = code(&compiled, "legacy_missing").expect("legacy missing");
    assert!(legacy.contains("when_missing"));
    assert!(!legacy.contains("HOLD_AFFECTED"));
    assert!(
        compiled
            .diagnostics
            .iter()
            .all(|diag| diag.detail != "false")
    );
    assert!(executable(&compiled));
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Negate(inner) => match inner.kind.unwrap() {
            gate::Kind::Signal(signal) => assert!(signal.when_missing),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_present_universe_with_no_domain_is_not_executable() {
    let mut flow = rule("all", vec![block("block")]);
    flow.select_mode = i32::from(SelectMode::AllExceptListed);
    flow.universe = Some(TargetUniverse::default());
    let (_, compiled) = run(flow, false);
    assert!(!executable(&compiled));
    let detail = code(&compiled, "not_executable").expect("hard");
    assert!(detail.contains("unspecified"));
    assert!(detail.contains("not the whole phone"));
    assert!(
        !compiled
            .nodes
            .iter()
            .any(|node| node.path.starts_with("respond"))
    );

    let mut stored = rule("legacy", vec![block("block")]);
    stored.select_mode = i32::from(SelectMode::AllExceptListed);
    let (_, compiled) = run(stored, false);
    assert!(executable(&compiled));
    assert_eq!(
        code(&compiled, "legacy_universe").expect("legacy universe"),
        "absent universe keeps today's all-except match"
    );
}

#[test]
fn stored_empty_weekdays_stay_executable() {
    let mut flow = rule("hours", vec![block("block")]);
    flow.gate = Some(schedule(Vec::new(), 9 * 60, 17 * 60));
    let (saved, compiled) = run(flow, false);
    assert!(executable(&compiled));
    let detail = code(&compiled, "legacy_empty_days").expect("legacy days");
    assert!(detail.contains("no days"));
    assert!(detail.contains("every day"));
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Schedule(schedule) => assert_eq!(schedule.windows[0].days, [] as [i32; 0]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_new_edit_with_empty_weekdays_is_not_executable() {
    let mut flow = rule("hours", vec![block("block")]);
    flow.gate = Some(schedule(Vec::new(), 9 * 60, 17 * 60));
    let (saved, compiled) = run(flow, true);
    assert!(!executable(&compiled));
    assert!(code(&compiled, "legacy_empty_days").is_none());
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Schedule(schedule) => assert_eq!(schedule.windows[0].days, [] as [i32; 0]),
        other => panic!("{other:?}"),
    }
}

#[test]
fn duplicate_ids_are_not_executable() {
    let flows = bundle(
        vec![
            rule("same", vec![block("a")]),
            rule("same", vec![block("b")]),
        ],
        Vec::new(),
    );
    let compiled = compile_policy(&CompileInput::new(&flows));
    assert_eq!(compiled.policy_revision, 4);
    assert_eq!(compiled.flows.len(), 2);
    assert!(compiled.flows.iter().all(|flow| !executable(flow)));

    let (_, nodes) = run(rule("rule", vec![block("same"), block("same")]), false);
    assert!(!executable(&nodes));
    assert!(code(&nodes, "duplicate").is_some());
}

#[test]
fn an_invalid_range_is_not_executable() {
    let mut negative = rule("quota", vec![block("block")]);
    negative.gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            limit: -1,
            window: i32::from(QuotaWindow::Day),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    let (saved, compiled) = run(negative, false);
    assert!(!executable(&compiled));
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Quota(quota) => assert_eq!(quota.limit, -1),
        other => panic!("{other:?}"),
    }

    let mut minute = rule("clock", vec![block("block")]);
    minute.gate = Some(schedule(vec![i32::from(DayOfWeek::Monday)], 2000, 17 * 60));
    let (_, compiled) = run(minute, false);
    assert!(!executable(&compiled));
    assert_eq!(
        code(&compiled, "not_executable").expect("minute"),
        "schedule minute outside 0..1439"
    );

    let mut closed = rule("closed", vec![block("block")]);
    closed.gate = Some(schedule(vec![i32::from(DayOfWeek::Monday)], 0, 0));
    let (_, compiled) = run(closed, false);
    assert!(!executable(&compiled));
}

#[test]
fn a_schedule_end_of_1440_is_executable() {
    let mut flow = rule("day", vec![block("block")]);
    flow.gate = Some(schedule(vec![i32::from(DayOfWeek::Monday)], 0, 1440));
    let (saved, compiled) = run(flow, false);
    assert!(executable(&compiled));
    assert!(
        compiled
            .nodes
            .iter()
            .any(|node| node.path == "respond.steps.0")
    );
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Schedule(schedule) => assert_eq!(schedule.windows[0].end_minute, 1440),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_missing_provider_is_not_executable() {
    let mut flow = rule("places", vec![block("block")]);
    flow.universe = Some(TargetUniverse {
        domain: i32::from(UniverseDomain::ProviderDomain),
        provider_id: "missing.provider".into(),
    });
    let (_, compiled) = run(flow, false);
    assert!(!executable(&compiled));
    assert_eq!(
        code(&compiled, "not_executable").expect("provider"),
        "missing provider"
    );
}

#[test]
fn an_unsupported_action_is_not_a_block() {
    let flow = rule(
        "why",
        vec![ResponseStep {
            from_attempt: 1,
            node_id: "why".into(),
            action: Some(response_step::Action::WhyPrompt(WhyPromptAction {
                min_chars: 8,
            })),
            ..ResponseStep::default()
        }],
    );
    let (saved, compiled) = run(flow, false);
    assert!(!executable(&compiled));
    assert_eq!(code(&compiled, "unavailable").expect("why"), "why_prompt");
    assert!(
        !compiled
            .nodes
            .iter()
            .any(|node| node.path.starts_with("respond"))
    );
    match saved.respond.as_ref().unwrap().steps[0].action.as_ref() {
        Some(response_step::Action::WhyPrompt(_)) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_flow_cannot_add_a_device_outside_its_profile() {
    let mut flow = rule("focus-rule", vec![block("block")]);
    flow.profile_id = "focus".into();
    flow.device_scope = only(&["pixel", "cap"]);
    let owned = bundle(
        vec![flow],
        vec![Profile {
            id: "focus".into(),
            enabled: true,
            device_scope: only(&["pixel"]),
            ..Profile::default()
        }],
    );
    let compiled = compile_policy(&CompileInput::new(&owned));
    assert!(!executable(&compiled.flows[0]));
    assert!(
        code(&compiled.flows[0], "not_executable")
            .expect("scope")
            .contains("outside")
    );
    assert_eq!(
        owned.flows[0]
            .device_scope
            .as_ref()
            .unwrap()
            .kind
            .as_ref()
            .map(|kind| match kind {
                device_scope::Kind::Only(list) => list.device_ids.clone(),
                device_scope::Kind::All(_) | device_scope::Kind::Platforms(_) => Vec::new(),
            }),
        Some(vec!["pixel".to_owned(), "cap".to_owned()])
    );
}

#[test]
fn an_hour_quota_cannot_be_combined() {
    let (saved, compiled) = run(quota(QuotaWindow::Hour, QuotaPool::Combined, false), false);
    assert!(!executable(&compiled));
    match saved.gate.unwrap().kind.unwrap() {
        gate::Kind::Quota(quota) => {
            assert_eq!(quota.window(), QuotaWindow::Hour);
            assert_eq!(quota.pool(), QuotaPool::Combined);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(code(&compiled, "quota_pool").expect("pool"), "combined");

    let (_, per_target) = run(quota(QuotaWindow::Day, QuotaPool::PerTarget, false), false);
    assert!(executable(&per_target));
    assert_eq!(
        code(&per_target, "quota_pool").expect("per target"),
        "per_target"
    );

    let (_, media) = run(quota(QuotaWindow::Day, QuotaPool::Combined, true), false);
    assert!(executable(&media));

    let (_, hour) = run(
        quota(QuotaWindow::Hour, QuotaPool::Unspecified, true),
        false,
    );
    assert!(executable(&hour));
}

fn quota(window: QuotaWindow, pool: QuotaPool, count_media: bool) -> Flow {
    let mut flow = rule("usage", vec![block("block")]);
    flow.gate = Some(Gate {
        node_id: "quota".into(),
        kind: Some(gate::Kind::Quota(QuotaGate {
            window: i32::from(window),
            pool: i32::from(pool),
            limit: 30,
            rolling_minutes: 15,
            count_media,
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    flow
}

#[test]
fn warn_reflect_and_delay_are_executable() {
    let cases = [
        (response_step::Action::Warn(WarnAction {}), "warn"),
        (
            response_step::Action::Reflect(ReflectAction { seconds: 30 }),
            "reflect",
        ),
        (
            response_step::Action::Delay(DelayAction {
                seconds: 30,
                ..DelayAction::default()
            }),
            "delay",
        ),
    ];
    for (action, name) in cases {
        let (_, compiled) = run(
            rule(
                name,
                vec![ResponseStep {
                    from_attempt: 1,
                    node_id: name.into(),
                    action: Some(action),
                    ..ResponseStep::default()
                }],
            ),
            false,
        );
        assert!(executable(&compiled), "{name}");
        assert!(code(&compiled, "unavailable").is_none(), "{name}");
        assert_eq!(compiled.nodes.len(), 1, "{name}");
        assert_eq!(compiled.nodes[0].path, "respond.steps.0", "{name}");
        assert_eq!(compiled.nodes[0].node_id, name, "{name}");
    }
}

#[test]
fn redirect_and_display_filter_are_executable() {
    let cases = [
        (
            response_step::Action::Redirect(RedirectAction {
                target: Some(SelectorRef {
                    kind: "app".into(),
                    key: "com.example.companion".into(),
                    ..SelectorRef::default()
                }),
            }),
            "redirect",
        ),
        (
            response_step::Action::DisplayFilter(DisplayFilterAction {
                grayscale: true,
                dim_percent: 50,
                mute_notifications: false,
            }),
            "display_filter",
        ),
    ];
    for (action, name) in cases {
        let (_, compiled) = run(
            rule(
                name,
                vec![ResponseStep {
                    from_attempt: 1,
                    node_id: name.into(),
                    action: Some(action),
                    ..ResponseStep::default()
                }],
            ),
            false,
        );
        assert!(executable(&compiled), "{name}");
        assert!(code(&compiled, "unavailable").is_none(), "{name}");
        assert_eq!(compiled.nodes.len(), 1, "{name}");
        assert_eq!(compiled.nodes[0].path, "respond.steps.0", "{name}");
        assert_eq!(compiled.nodes[0].node_id, name, "{name}");
    }
}

#[test]
fn invalid_redirect_target_is_not_executable() {
    let (_, compiled) = run(
        rule(
            "bad_redirect",
            vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Redirect(RedirectAction::default())),
                ..ResponseStep::default()
            }],
        ),
        false,
    );
    assert!(!executable(&compiled));
    assert_eq!(
        code(&compiled, "not_executable"),
        Some("redirect target requires provider_id or kind")
    );
}

#[test]
fn invalid_display_filter_is_not_executable() {
    let (_, compiled) = run(
        rule(
            "bad_dim",
            vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::DisplayFilter(DisplayFilterAction {
                    dim_percent: 101,
                    ..DisplayFilterAction::default()
                })),
                ..ResponseStep::default()
            }],
        ),
        false,
    );
    assert!(!executable(&compiled));

    let (_, compiled2) = run(
        rule(
            "empty_filter",
            vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::DisplayFilter(
                    DisplayFilterAction::default(),
                )),
                ..ResponseStep::default()
            }],
        ),
        false,
    );
    assert!(!executable(&compiled2));
}

#[test]
fn why_prompt_is_not_executable() {
    let (_, compiled) = run(
        rule(
            "why_prompt",
            vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::WhyPrompt(WhyPromptAction {
                    min_chars: 10,
                })),
                ..ResponseStep::default()
            }],
        ),
        false,
    );
    assert!(!executable(&compiled));
    assert_eq!(code(&compiled, "unavailable"), Some("why_prompt"));
    assert!(
        !compiled
            .nodes
            .iter()
            .any(|node| node.path.starts_with("respond"))
    );
}

#[test]
fn non_positive_reflect_and_delay_are_rejected() {
    for (action, name, err) in [
        (
            response_step::Action::Reflect(ReflectAction { seconds: 0 }),
            "reflect",
            "reflect seconds <= 0",
        ),
        (
            response_step::Action::Delay(DelayAction {
                seconds: 0,
                ..DelayAction::default()
            }),
            "delay",
            "delay seconds <= 0",
        ),
    ] {
        let (_, compiled) = run(
            rule(
                name,
                vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(action),
                    ..ResponseStep::default()
                }],
            ),
            false,
        );
        assert!(!executable(&compiled), "{name}");
        assert_eq!(code(&compiled, "not_executable"), Some(err), "{name}");
    }
}

#[test]
fn a_block_is_executable() {
    let (_, compiled) = run(rule("block", vec![block("block")]), false);
    assert!(executable(&compiled));
    assert!(code(&compiled, "not_executable").is_none());
    assert_eq!(compiled.nodes.len(), 1);
    assert_eq!(compiled.nodes[0].path, "respond.steps.0");
    assert_eq!(compiled.nodes[0].node_id, "block");

    let mut close = rule("close", vec![block("close")]);
    if let Some(response_step::Action::Block(action)) =
        close.respond.as_mut().unwrap().steps[0].action.as_mut()
    {
        action.dismiss = true;
    }
    let (_, compiled) = run(close, false);
    assert!(executable(&compiled));
}

#[test]
fn a_keyed_test_provider_compiles_without_a_package_branch() {
    let manifest = ExtensionManifest {
        id: "test.provider".into(),
        selectors: vec![SelectorSpec {
            kind: "resource".into(),
            r#match: i32::from(SelectorMatch::Exact),
            ..SelectorSpec::default()
        }],
        signals: vec![
            fact("flag", ValueType::Bool, false),
            fact("count", ValueType::Int, false),
            fact("amount", ValueType::Double, false),
            fact("label", ValueType::String, false),
            fact("place", ValueType::String, true),
        ],
        ..ExtensionManifest::default()
    };
    let mut flow = rule("deck", vec![block("block")]);
    flow.selects = vec![SelectorRef {
        extension_id: "test.provider".into(),
        kind: "resource".into(),
        key: "com.example.deck".into(),
        ..SelectorRef::default()
    }];
    flow.gate = Some(Gate {
        node_id: "all".into(),
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                signal("flag", "", ComparisonOp::Eq, value::Kind::BoolValue(true)),
                signal("count", "", ComparisonOp::Ge, value::Kind::IntValue(1)),
                signal(
                    "amount",
                    "",
                    ComparisonOp::Gt,
                    value::Kind::DoubleValue(0.5),
                ),
                signal(
                    "label",
                    "",
                    ComparisonOp::Contains,
                    value::Kind::StringValue("deck".into()),
                ),
                signal(
                    "place",
                    "home",
                    ComparisonOp::Eq,
                    value::Kind::StringValue("home".into()),
                ),
            ],
        })),
        ..Gate::default()
    });
    let owned = bundle(vec![flow], Vec::new());
    let catalog = [manifest];
    let compiled = compile_policy(&CompileInput {
        bundle: &owned,
        catalog: &catalog,
        new_edit: false,
    });
    assert!(executable(&compiled.flows[0]));
    assert_eq!(owned.flows[0].selects[0].key, "com.example.deck");
    assert!(
        compiled.flows[0]
            .nodes
            .iter()
            .any(|node| node.node_id == "place")
    );
    assert!(
        compiled.flows[0]
            .nodes
            .iter()
            .any(|node| node.node_id == "amount")
    );
    assert!(code(&compiled.flows[0], "not_executable").is_none());
}

fn fact(id: &str, typed: ValueType, keyed: bool) -> SignalSpec {
    SignalSpec {
        id: id.to_owned(),
        r#type: i32::from(typed),
        keyed,
        ..SignalSpec::default()
    }
}

fn signal(id: &str, key: &str, op: ComparisonOp, kind: value::Kind) -> Gate {
    Gate {
        node_id: id.to_owned(),
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "test.provider".into(),
            signal_id: id.to_owned(),
            key: key.to_owned(),
            comparison: Some(Comparison {
                op: i32::from(op),
                operand: Some(Value { kind: Some(kind) }),
            }),
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

#[test]
fn screen_watch_and_night_flows_are_deferred() {
    let mut screen = rule("watch", vec![block("block")]);
    screen.screen_watch = true;
    let (_, compiled) = run(screen, false);
    assert!(!executable(&compiled));
    assert_eq!(code(&compiled, "deferred").expect("screen"), "screen-watch");
    assert!(
        !compiled
            .nodes
            .iter()
            .any(|node| node.path.starts_with("respond"))
    );

    let (_, compiled) = run(rule("night:sleep:ramp", vec![block("block")]), false);
    assert!(!executable(&compiled));
    assert_eq!(
        code(&compiled, "deferred").expect("night"),
        "night-generated"
    );
    assert!(
        !compiled
            .nodes
            .iter()
            .any(|node| node.path.starts_with("respond"))
    );
}
