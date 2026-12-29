use lockin_proto::common::v1::{Value, WeeklyWindow, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::policy::v1::{
    BlockAction, ClockBoundary, CompiledPolicy, DelayAction, DisplayFilterAction, EvalContext,
    Event, Flow, FlowAttempts, Gate, HitSource, Lockout, MissingInput, MissingPolicy, QuotaGate,
    RedirectAction, ReflectAction, ResponseLadder, ResponseStep, ScheduleGate, SelectorHit,
    SignalGate, TransitionStatus, WarnAction, WhyPromptAction, event, gate, response_step,
};
use lockin_proto::sync::v1::{OpenEpisode, PolicyBundle, RuntimeState};
use prost::Message;

use crate::flow_compile::{CompileInput, compile_policy};

use super::{Snapshot, transition};

const APPS: &str = "lockin.builtin.apps";
const POLICY: i64 = 4;
const REDDIT: &str = "com.reddit.frontpage";
const LAUNCHER: &str = "com.android.launcher";

fn app(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: package.into(),
        ..SelectorRef::default()
    }
}

fn block_step(node_id: &str, minutes: i32) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        node_id: node_id.into(),
        action: Some(response_step::Action::Block(BlockAction {
            lockout_minutes: minutes,
            ..BlockAction::default()
        })),
        ..ResponseStep::default()
    }
}

fn rule(id: &str, package: &str, steps: Vec<ResponseStep>) -> Flow {
    Flow {
        id: id.into(),
        enabled: true,
        selects: vec![app(package)],
        respond: Some(ResponseLadder {
            steps,
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn compiled(flows: Vec<Flow>) -> (PolicyBundle, CompiledPolicy) {
    let bundle = PolicyBundle {
        revision: POLICY,
        flows,
        ..PolicyBundle::default()
    };
    let compiled = compile_policy(&CompileInput::new(&bundle));
    (bundle, compiled)
}

fn foreground(at: i64, id: &str, package: &str, state_revision: i64) -> Event {
    Event {
        at_unix_ms: at,
        event_id: id.into(),
        policy_revision: POLICY,
        state_revision,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: package.into(),
            source: HitSource::Foreground.into(),
            selectors: vec![app(package)],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn drive(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    prior: &RuntimeState,
    at: i64,
    package: &str,
    id: &str,
) -> lockin_proto::policy::v1::Transition {
    let event = foreground(at, id, package, prior.state_revision);
    let snapshot = Snapshot::new(at, 0, package, "pixel", true, &event);
    transition(bundle, compiled, &snapshot, prior)
}

fn clock(at: i64, id: &str, package: &str, state_revision: i64) -> Event {
    Event {
        at_unix_ms: at,
        event_id: id.into(),
        policy_revision: POLICY,
        state_revision,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "schedule".into(),
            wake_id: id.into(),
            foreground: Some(SelectorHit {
                app_id: package.into(),
                source: HitSource::Foreground.into(),
                selectors: vec![app(package)],
                ..SelectorHit::default()
            }),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    }
}

fn run<'a>(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    prior: &RuntimeState,
    event: &'a Event,
    package: &'a str,
    continuity: bool,
    signals: &'a [SignalValue],
    session_minutes: i32,
) -> lockin_proto::policy::v1::Transition {
    let mut snapshot = Snapshot::new(event.at_unix_ms, 0, package, "pixel", continuity, event);
    snapshot.signals = signals;
    snapshot.session_minutes = session_minutes;
    transition(bundle, compiled, &snapshot, prior)
}

fn schedule(start: i32, end: i32) -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: start,
                end_minute: end,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    }
}

fn ready(present: bool) -> SignalValue {
    SignalValue {
        extension_id: "facts".into(),
        signal_id: "ready".into(),
        value: present.then_some(Value {
            kind: Some(value::Kind::BoolValue(true)),
        }),
        ..SignalValue::default()
    }
}

fn signal_rule(policy: MissingPolicy, when_missing: bool) -> Flow {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: "facts".into(),
            signal_id: "ready".into(),
            when_missing,
            ..SignalGate::default()
        })),
        ..Gate::default()
    });
    flow.missing_input = Some(MissingInput {
        policy: policy.into(),
        ..MissingInput::default()
    });
    flow
}

fn runtime(step: &lockin_proto::policy::v1::Transition) -> RuntimeState {
    RuntimeState::decode(step.runtime_wire.as_slice()).expect("runtime")
}

fn attempt_count(step: &lockin_proto::policy::v1::Transition, flow_id: &str) -> i32 {
    runtime(step)
        .attempts
        .iter()
        .find(|row| row.flow_id == flow_id)
        .map_or(0, |row| row.count)
}

fn block_owners(step: &lockin_proto::policy::v1::Transition) -> Vec<&str> {
    step.effects
        .iter()
        .filter(|effect| {
            matches!(
                effect.step.as_ref().and_then(|step| step.action.as_ref()),
                Some(response_step::Action::Block(_))
            )
        })
        .map(|effect| effect.flow_id.as_str())
        .collect()
}

#[test]
fn two_foreground_callbacks_for_the_same_app_do_not_increment() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let first = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    let second = drive(&bundle, &compiled, &runtime(&first), 5_000, REDDIT, "again");
    assert_eq!(attempt_count(&first, "reddit"), 1);
    assert_eq!(attempt_count(&second, "reddit"), 1);
    assert_eq!(first.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&first), vec!["reddit"]);
    assert_eq!(second.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&second), vec!["reddit"]);
}

#[test]
fn leave_and_return_increments_once() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let opened = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    let left = drive(
        &bundle,
        &compiled,
        &runtime(&opened),
        5_000,
        LAUNCHER,
        "leave",
    );
    let returned = drive(
        &bundle,
        &compiled,
        &runtime(&left),
        10_000,
        REDDIT,
        "return",
    );
    assert_eq!(attempt_count(&opened, "reddit"), 1);
    assert_eq!(attempt_count(&left, "reddit"), 1);
    assert_eq!(attempt_count(&returned, "reddit"), 2);
    assert_eq!(opened.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&opened), vec!["reddit"]);
    assert_eq!(left.status(), TransitionStatus::Applied);
    assert_eq!(
        left.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(returned.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&returned), vec!["reddit"]);
}

#[test]
fn the_same_event_id_twice_does_not_increment() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let first = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "same",
    );
    let second = drive(&bundle, &compiled, &runtime(&first), 5_000, REDDIT, "same");
    assert_eq!(attempt_count(&first, "reddit"), 1);
    assert_eq!(attempt_count(&second, "reddit"), 1);
    assert_eq!(runtime(&first).state_revision, 1);
    assert_eq!(
        runtime(&second).state_revision,
        1,
        "a duplicate does not advance the revision"
    );
    assert_eq!(
        runtime(&second)
            .applied_event_ids
            .iter()
            .filter(|id| id.as_str() == "same")
            .count(),
        1
    );
}

#[test]
fn the_event_window_evicts_the_oldest_id_and_keeps_the_last_256() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let mut prior = RuntimeState::default();
    for index in 0..300 {
        let step = drive(
            &bundle,
            &compiled,
            &prior,
            i64::from(index) * 1_000,
            REDDIT,
            &format!("id-{index}"),
        );
        assert_eq!(step.status(), TransitionStatus::Applied);
        assert_eq!(
            runtime(&step).state_revision,
            i64::from(index) + 1,
            "each applied transition advances the revision"
        );
        prior = runtime(&step);
    }
    assert_eq!(prior.state_revision, 300);
    assert_eq!(prior.applied_event_ids.len(), 256);
    assert!(!prior.applied_event_ids.iter().any(|id| id == "id-0"));
    assert!(prior.applied_event_ids.iter().any(|id| id == "id-299"));

    let duplicate = drive(&bundle, &compiled, &prior, 300_000, REDDIT, "id-299");
    assert_eq!(duplicate.status(), TransitionStatus::Applied);
    assert!(duplicate.trace.iter().any(|item| item.code == "duplicate"));
    assert_eq!(duplicate.runtime_wire, prior.encode_to_vec());

    let evicted = drive(&bundle, &compiled, &prior, 301_000, REDDIT, "id-0");
    assert_eq!(evicted.status(), TransitionStatus::Applied);
    assert_eq!(runtime(&evicted).state_revision, 301);
}

#[test]
fn a_repeated_event_does_not_extend_a_30_minute_hold() {
    const OPENED_AT: i64 = 1_000_000;
    const HOLD_UNTIL: i64 = OPENED_AT + 30 * 60_000;
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 30)])]);
    let opened = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        OPENED_AT,
        REDDIT,
        "open",
    );
    let again = drive(
        &bundle,
        &compiled,
        &runtime(&opened),
        OPENED_AT + 10 * 60_000,
        REDDIT,
        "later",
    );
    assert_eq!(runtime(&opened).lockouts[0].until_unix_ms, HOLD_UNTIL);
    assert_eq!(runtime(&again).lockouts[0].until_unix_ms, HOLD_UNTIL);
    assert_eq!(attempt_count(&again, "reddit"), 1);
    assert_eq!(opened.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&opened), vec!["reddit"]);
    assert_eq!(again.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&again), vec!["reddit"]);
}

#[test]
fn a_stale_revision_emits_nothing_and_does_not_change_the_counter() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let prior = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "reddit".into(),
            count: 2,
            window_started_unix_ms: 0,
        }],
        ..RuntimeState::default()
    };
    let mut event = foreground(0, "stale", REDDIT, prior.state_revision);
    event.policy_revision = POLICY + 1;
    let snapshot = Snapshot::new(0, 0, REDDIT, "pixel", true, &event);
    let step = transition(&bundle, &compiled, &snapshot, &prior);
    assert_eq!(step.status(), TransitionStatus::RejectedStale);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(attempt_count(&step, "reddit"), 2);
    assert_eq!(step.runtime_wire, prior.encode_to_vec());

    let mut revised = prior.clone();
    revised.state_revision = 6;
    let mut event = foreground(0, "state", REDDIT, 0);
    event.state_revision = 7;
    event.policy_revision = POLICY;
    let snapshot = Snapshot::new(0, 0, REDDIT, "pixel", true, &event);
    let mismatch = transition(&bundle, &compiled, &snapshot, &revised);
    assert_eq!(mismatch.status(), TransitionStatus::RejectedStale);
    assert_eq!(
        mismatch.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(mismatch.runtime_wire, revised.encode_to_vec());
}

#[test]
fn a_not_executable_flow_with_a_block_step_emits_no_block() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 0,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let (bundle, compiled) = compiled(vec![flow]);
    let step = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert!(step.trace.iter().any(|item| item.code == "not_executable"));
}

#[test]
fn an_empty_ladder_emits_no_block() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, Vec::new())]);
    let step = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert!(step.trace.iter().any(|item| item.code == "empty_ladder"));
    assert!(step.trace.iter().any(|item| item.code == "not_executable"));
}

#[test]
fn warn_emits_intent_and_status_applied() {
    let flow = rule(
        "reddit",
        REDDIT,
        vec![ResponseStep {
            from_attempt: 1,
            node_id: "warn".into(),
            action: Some(response_step::Action::Warn(WarnAction::default())),
            ..ResponseStep::default()
        }],
    );
    let (bundle, compiled) = compiled(vec![flow]);
    let step = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(step.effects[0].id, "reddit:warn");
    assert_eq!(step.effects[0].flow_id, "reddit");
    assert_eq!(step.effects[0].node_id, "warn");
    assert!(!step.trace.iter().any(|item| item.code == "unavailable"));
}

#[test]
fn reflect_and_delay_emit_intent_and_status_applied() {
    for (action, name) in [
        (
            response_step::Action::Reflect(ReflectAction { seconds: 15 }),
            "reflect",
        ),
        (
            response_step::Action::Delay(DelayAction {
                seconds: 15,
                ..DelayAction::default()
            }),
            "delay",
        ),
    ] {
        let flow = rule(
            "reddit",
            REDDIT,
            vec![ResponseStep {
                from_attempt: 1,
                node_id: name.into(),
                action: Some(action),
                ..ResponseStep::default()
            }],
        );
        let (bundle, compiled) = compiled(vec![flow]);
        let step = drive(
            &bundle,
            &compiled,
            &RuntimeState::default(),
            0,
            REDDIT,
            "open",
        );
        assert_eq!(step.status(), TransitionStatus::Applied, "{name}");
        assert_eq!(step.effects.len(), 1, "{name}");
        assert_eq!(step.effects[0].id, format!("reddit:{name}"), "{name}");
    }
}

#[test]
fn unexecutable_action_emits_no_intent_and_status_held() {
    let flow = rule(
        "reddit",
        REDDIT,
        vec![ResponseStep {
            from_attempt: 1,
            node_id: "why_prompt".into(),
            action: Some(response_step::Action::WhyPrompt(WhyPromptAction::default())),
            ..ResponseStep::default()
        }],
    );
    let (bundle, compiled) = compiled(vec![flow]);
    let step = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert!(step.trace.iter().any(|item| item.code == "unavailable"));
}

#[test]
fn redirect_and_display_filter_emit_intent_and_status_applied() {
    for (action, name) in [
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
                dim_percent: 40,
                mute_notifications: false,
            }),
            "display_filter",
        ),
    ] {
        let flow = rule(
            "reddit",
            REDDIT,
            vec![ResponseStep {
                from_attempt: 1,
                node_id: name.into(),
                action: Some(action),
                ..ResponseStep::default()
            }],
        );
        let (bundle, compiled) = compiled(vec![flow]);
        let step = drive(
            &bundle,
            &compiled,
            &RuntimeState::default(),
            0,
            REDDIT,
            "open",
        );
        assert_eq!(step.status(), TransitionStatus::Applied, "{name}");
        assert_eq!(step.effects.len(), 1, "{name}");
        assert_eq!(step.effects[0].id, format!("reddit:{name}"), "{name}");
        assert_eq!(step.effects[0].flow_id, "reddit", "{name}");
        assert_eq!(step.effects[0].node_id, name, "{name}");
    }
}

#[test]
fn an_executable_block_emits_one_intent_owned_by_that_flow() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let step = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&step), vec!["reddit"]);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(attempt_count(&step, "reddit"), 1);
}

#[test]
fn releasing_rule_a_does_not_drop_rule_b() {
    let mut rule_a = rule("a", REDDIT, vec![block_step("a-block", 0)]);
    rule_a.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let rule_b = rule("b", REDDIT, vec![block_step("b-block", 0)]);
    let (bundle, compiled) = compiled(vec![rule_a, rule_b]);
    let opened = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        30 * 60_000,
        REDDIT,
        "open",
    );
    let mut owners = block_owners(&opened);
    owners.sort_unstable();
    assert_eq!(owners, vec!["a", "b"]);
    let later = drive(
        &bundle,
        &compiled,
        &runtime(&opened),
        60 * 60_000,
        REDDIT,
        "edge",
    );
    assert_eq!(later.status(), TransitionStatus::Applied);
    assert_eq!(later.effects.len(), 1);
    assert_eq!(block_owners(&later), vec!["b"]);
    assert_eq!(attempt_count(&later, "a"), 1);
    assert_eq!(attempt_count(&later, "b"), 1);
    let releases: Vec<_> = later
        .trace
        .iter()
        .filter(|item| item.code == "release")
        .map(|item| item.node_id.as_str())
        .collect();
    assert_eq!(releases, vec!["a"]);
}

#[test]
fn a_wake_at_a_schedule_edge_does_not_increment_the_attempt() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let (bundle, compiled) = compiled(vec![flow]);
    let opened = drive(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        0,
        REDDIT,
        "open",
    );
    assert_eq!(opened.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&opened), vec!["reddit"]);
    assert_eq!(attempt_count(&opened, "reddit"), 1);
    let prior = runtime(&opened);
    let at = 60 * 60_000;
    let event = Event {
        at_unix_ms: at,
        event_id: "edge".into(),
        policy_revision: POLICY,
        state_revision: prior.state_revision,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: "schedule".into(),
            wake_id: "edge".into(),
            foreground: Some(SelectorHit {
                app_id: REDDIT.into(),
                source: HitSource::Foreground.into(),
                selectors: vec![app(REDDIT)],
                ..SelectorHit::default()
            }),
            ..ClockBoundary::default()
        })),
        ..Event::default()
    };
    let snapshot = Snapshot::new(at, 0, REDDIT, "pixel", true, &event);
    let woke = transition(&bundle, &compiled, &snapshot, &prior);
    assert_eq!(attempt_count(&woke, "reddit"), 1);
    assert_eq!(woke.status(), TransitionStatus::Applied);
    assert_eq!(
        woke.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert!(woke.wake_ups.iter().any(|wake| wake.wake_id == "edge"));
}

#[test]
fn a_wake_at_the_inclusive_start_records_attempt_one() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(schedule(60, 120));
    let (bundle, compiled) = compiled(vec![flow]);
    let at = 60 * 60_000;
    let event = clock(at, "start", REDDIT, 0);
    let step = run(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        &event,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&step), vec!["reddit"]);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(attempt_count(&step, "reddit"), 1);
}

#[test]
fn a_second_wake_inside_the_window_does_not_increment() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(schedule(60, 120));
    let (bundle, compiled) = compiled(vec![flow]);
    let opened = clock(60 * 60_000, "start", REDDIT, 0);
    let first = run(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        &opened,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(attempt_count(&first, "reddit"), 1);
    let later = clock(
        90 * 60_000,
        "inside",
        REDDIT,
        runtime(&first).state_revision,
    );
    let second = run(
        &bundle,
        &compiled,
        &runtime(&first),
        &later,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(second.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(&second), vec!["reddit"]);
    assert_eq!(attempt_count(&second, "reddit"), 1);
}

#[test]
fn a_missing_hold_affected_fact_does_not_increment() {
    let (bundle, compiled) = compiled(vec![signal_rule(MissingPolicy::HoldAffected, true)]);
    let event = foreground(0, "e1", REDDIT, 0);
    let step = run(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        &event,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(attempt_count(&step, "reddit"), 0);
    assert_eq!(step.runtime_wire, RuntimeState::default().encode_to_vec());
    assert_eq!(runtime(&step).open_episodes, [] as [OpenEpisode; 0]);
}

#[test]
fn the_same_package_after_the_fact_is_present_records_attempt_one() {
    let (bundle, compiled) = compiled(vec![signal_rule(MissingPolicy::HoldAffected, true)]);
    let held_event = foreground(0, "e1", REDDIT, 0);
    let held = run(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        &held_event,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(held.status(), TransitionStatus::Held);
    assert_eq!(attempt_count(&held, "reddit"), 0);
    let present = ready(true);
    let event = foreground(5_000, "e2", REDDIT, 0);
    let step = run(
        &bundle,
        &compiled,
        &runtime(&held),
        &event,
        REDDIT,
        true,
        std::slice::from_ref(&present),
        0,
    );
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(attempt_count(&step, "reddit"), 1);
    assert_eq!(block_owners(&step), vec!["reddit"]);
    assert_eq!(step.effects.len(), 1);
}

#[test]
fn continuity_unproven_does_not_move_the_deadline() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 30)])]);
    let prior = RuntimeState {
        lockouts: vec![Lockout {
            flow_id: "reddit".into(),
            until_unix_ms: 5_000_000,
            ..Lockout::default()
        }],
        ..RuntimeState::default()
    };
    let event = foreground(1_000_000, "jump", REDDIT, 0);
    let step = run(&bundle, &compiled, &prior, &event, REDDIT, false, &[], 45);
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(step.runtime_wire, prior.encode_to_vec());
    assert_eq!(runtime(&step).lockouts[0].until_unix_ms, 5_000_000);
    assert_eq!(attempt_count(&step, "reddit"), 0);
}

#[test]
fn unspecified_missing_policy_with_when_missing_false_does_not_hold() {
    let (bundle, compiled) = compiled(vec![signal_rule(MissingPolicy::Unspecified, false)]);
    let event = foreground(0, "e1", REDDIT, 0);
    let step = run(
        &bundle,
        &compiled,
        &RuntimeState::default(),
        &event,
        REDDIT,
        true,
        &[],
        0,
    );
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(attempt_count(&step, "reddit"), 0);
    assert!(
        !step
            .trace
            .iter()
            .any(|item| item.detail == "hold" || item.code == "not_executable")
    );
}

const MINUTE_MS: i64 = 60_000;

fn window_ending_at_noon() -> (Flow, i64, i64) {
    let start_minute = 10 * 60;
    let end_minute = 12 * 60;
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(schedule(start_minute, end_minute));
    let now = i64::from(11 * 60) * MINUTE_MS;
    let end = i64::from(end_minute) * MINUTE_MS;
    let window = WeeklyWindow {
        start_minute,
        end_minute,
        ..WeeklyWindow::default()
    };
    assert!(crate::gate::in_window(
        &window,
        &EvalContext {
            now_unix_ms: now,
            ..EvalContext::default()
        }
    ));
    (flow, now, end)
}

#[test]
fn a_window_end_is_the_static_wake() {
    let (flow, now, end) = window_ending_at_noon();
    let (bundle, _) = compiled(vec![flow]);
    let runtime = RuntimeState::default();
    let wake = super::next_static_wake(&bundle, &runtime, now, 0);
    assert_eq!(wake, Some(end));
    let later = i64::from(11 * 60 + 30) * MINUTE_MS;
    assert!(later < end);
    assert_eq!(
        super::next_static_wake(&bundle, &runtime, later, 0),
        Some(end)
    );
    let following = i64::from(10 * 60 + 1_440) * MINUTE_MS;
    assert_eq!(
        super::next_static_wake(&bundle, &runtime, end, 0),
        Some(following)
    );
}

#[test]
fn the_same_inputs_return_the_same_static_wake() {
    let (flow, now, end) = window_ending_at_noon();
    let (bundle, _) = compiled(vec![flow]);
    let runtime = RuntimeState::default();
    assert_eq!(
        super::next_static_wake(&bundle, &runtime, now, 0),
        super::next_static_wake(&bundle, &runtime, now, 0)
    );
    assert_eq!(
        super::next_static_wake(&bundle, &runtime, now, 0),
        Some(end)
    );
}

#[test]
fn an_earlier_lockout_is_the_static_wake() {
    let (flow, now, end) = window_ending_at_noon();
    let (bundle, _) = compiled(vec![flow]);
    let until = now + 10 * MINUTE_MS;
    assert!(until < end);
    let runtime = RuntimeState {
        lockouts: vec![Lockout {
            flow_id: "reddit".into(),
            until_unix_ms: until,
            ..Lockout::default()
        }],
        ..RuntimeState::default()
    };
    assert_eq!(
        super::next_static_wake(&bundle, &runtime, now, 0),
        Some(runtime.lockouts[0].until_unix_ms)
    );
}

#[test]
fn no_window_and_no_lockout_has_no_static_wake() {
    let (bundle, _) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 30)])]);
    let now = i64::from(11 * 60) * MINUTE_MS;
    assert_eq!(
        super::next_static_wake(&bundle, &RuntimeState::default(), now, 0),
        None
    );
    let behind = RuntimeState {
        lockouts: vec![Lockout {
            flow_id: "reddit".into(),
            until_unix_ms: now,
            ..Lockout::default()
        }],
        ..RuntimeState::default()
    };
    assert_eq!(super::next_static_wake(&bundle, &behind, now, 0), None);
}

#[test]
fn a_quota_without_usage_has_no_static_wake() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block", 0)]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            limit: 7,
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    let (bundle, _) = compiled(vec![flow]);
    let now = i64::from(11 * 60) * MINUTE_MS;
    assert_eq!(
        super::next_static_wake(&bundle, &RuntimeState::default(), now, 0),
        None
    );
}

#[test]
fn held_transition_returns_unmutated_prior_runtime_wire() {
    let (bundle, compiled) = compiled(vec![signal_rule(MissingPolicy::HoldAffected, true)]);
    let prior = RuntimeState {
        state_revision: 5,
        applied_event_ids: vec!["prior-1".into(), "prior-2".into()],
        open_episodes: vec![OpenEpisode {
            id: "other".into(),
            flow_id: "other".into(),
            target_key: "com.other.app".into(),
            opened_at_unix_ms: 1_000,
            ..OpenEpisode::default()
        }],
        attempts: vec![FlowAttempts {
            flow_id: "other".into(),
            count: 3,
            window_started_unix_ms: 1_000,
            ..FlowAttempts::default()
        }],
        ..RuntimeState::default()
    };
    let event = foreground(5_000, "held-event", REDDIT, 5);
    let step = run(&bundle, &compiled, &prior, &event, REDDIT, true, &[], 0);
    assert_eq!(step.status(), TransitionStatus::Held);
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(step.runtime_wire, prior.encode_to_vec());
    let current = runtime(&step);
    assert_eq!(current.state_revision, 5);
    assert_eq!(current.applied_event_ids, vec!["prior-1", "prior-2"]);
    assert_eq!(current.open_episodes.len(), 1);
    assert_eq!(current.open_episodes[0].target_key, "com.other.app");
    assert_eq!(attempt_count(&step, "reddit"), 0);
    assert_eq!(attempt_count(&step, "other"), 3);
}

#[test]
fn exhausted_sequence_or_revision_holds_without_mutating_runtime() {
    let (bundle, compiled) = compiled(vec![rule("reddit", REDDIT, vec![block_step("block", 0)])]);
    let prior = RuntimeState {
        outbox_sequence: u64::MAX - 1,
        ..RuntimeState::default()
    };
    let step = drive(&bundle, &compiled, &prior, 1, REDDIT, "event");
    assert_eq!(step.status(), TransitionStatus::Held);
    assert!(
        step.trace
            .iter()
            .any(|item| item.code == "outbox_sequence_exhausted")
    );
    assert_eq!(
        step.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(step.runtime_wire, prior.encode_to_vec());

    let prior = RuntimeState {
        state_revision: i64::MAX,
        ..RuntimeState::default()
    };
    let step = drive(&bundle, &compiled, &prior, 1, REDDIT, "event");
    assert_eq!(step.status(), TransitionStatus::Held);
    assert!(
        step.trace
            .iter()
            .any(|item| item.code == "state_revision_exhausted")
    );
    assert_eq!(step.runtime_wire, prior.encode_to_vec());
}

#[test]
fn held_actuator_does_not_write_attempt_before_emit_block_decides() {
    let held_warn = Flow {
        id: "warn_flow".into(),
        enabled: true,
        selects: vec![app(REDDIT)],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 2,
                node_id: "warn_2".into(),
                action: Some(response_step::Action::Warn(WarnAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    let active_block = Flow {
        id: "block_flow".into(),
        enabled: true,
        selects: vec![app(REDDIT)],
        respond: Some(ResponseLadder {
            steps: vec![block_step("block_1", 0)],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };

    // Case 1: Only the held warn rule exists; no step matches attempt 1.
    let (bundle1, compiled1) = compiled(vec![held_warn.clone()]);
    let step1 = drive(
        &bundle1,
        &compiled1,
        &RuntimeState::default(),
        0,
        REDDIT,
        "e1",
    );
    assert_eq!(step1.status(), TransitionStatus::Held);
    assert_eq!(
        step1.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(attempt_count(&step1, "warn_flow"), 0);
    assert_eq!(step1.runtime_wire, RuntimeState::default().encode_to_vec());

    // Case 2: Both rules run together. Active block succeeds, held warn does not emit.
    let (bundle2, compiled2) = compiled(vec![held_warn, active_block]);
    let step2 = drive(
        &bundle2,
        &compiled2,
        &RuntimeState::default(),
        0,
        REDDIT,
        "e2",
    );
    assert_eq!(step2.status(), TransitionStatus::Applied);
    assert_eq!(step2.effects.len(), 1);
    assert_eq!(step2.effects[0].flow_id, "block_flow");
    assert_eq!(attempt_count(&step2, "block_flow"), 1);
    assert_eq!(
        attempt_count(&step2, "warn_flow"),
        0,
        "held warn must not write an attempt before emit_block decides"
    );
}
