use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, DisplayFilterAction, Event, Flow, FlowAttempts, HitSource, RedirectAction,
    ResponseLadder, ResponseStep, SelectorHit, SimulationMode, SimulationRequest, Transition,
    TransitionStatus, WarnAction, WhyPromptAction, event, response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use crate::flow_compile::{CompileInput, compile_policy};
use crate::transition::{Snapshot, transition};

use super::{fork_policy, simulate};

#[path = "simulate_replay_tests.rs"]
mod replay;

#[path = "simulate_usage_tests.rs"]
mod usage;

const POLICY: i64 = 4;
const REDDIT: &str = "com.reddit.frontpage";
const MAPS: &str = "com.google.android.apps.maps";
const APPS: &str = "lockin.builtin.apps";

fn app(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: package.into(),
        ..SelectorRef::default()
    }
}

fn block_step(node_id: &str) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        node_id: node_id.into(),
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    }
}

fn warn_step(node_id: &str) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        node_id: node_id.into(),
        action: Some(response_step::Action::Warn(WarnAction::default())),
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

fn bundle(flows: Vec<Flow>) -> PolicyBundle {
    PolicyBundle {
        revision: POLICY,
        flows,
        ..PolicyBundle::default()
    }
}

fn foreground(at: i64, id: &str, package: &str) -> Event {
    Event {
        at_unix_ms: at,
        event_id: id.into(),
        policy_revision: POLICY,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: package.into(),
            source: HitSource::Foreground.into(),
            selectors: vec![app(package)],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn request(
    id: &str,
    epoch: i64,
    mode: SimulationMode,
    candidate: Flow,
    replace: &str,
    runtime: &RuntimeState,
    events: Vec<Event>,
) -> SimulationRequest {
    SimulationRequest {
        request_id: id.into(),
        mode: mode.into(),
        draft_epoch: epoch,
        candidate_flow: Some(candidate),
        replace_flow_id: replace.into(),
        runtime_wire: runtime.encode_to_vec(),
        events,
        ..SimulationRequest::default()
    }
}

fn node_id(flow: &Flow) -> &str {
    flow.respond
        .as_ref()
        .and_then(|ladder| ladder.steps.first())
        .map_or("", |step| step.node_id.as_str())
}

fn attempt_count(step: &Transition, flow_id: &str) -> i32 {
    RuntimeState::decode(step.runtime_wire.as_slice())
        .expect("runtime")
        .attempts
        .iter()
        .find(|row| row.flow_id == flow_id)
        .map_or(0, |row| row.count)
}

fn block_owners(step: &Transition) -> Vec<&str> {
    step.effects
        .iter()
        .filter(|effect| {
            matches!(
                effect.step.as_ref().and_then(|item| item.action.as_ref()),
                Some(response_step::Action::Block(_))
            )
        })
        .map(|effect| effect.flow_id.as_str())
        .collect()
}

fn package_of(event: &Event) -> String {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => hit.app_id.clone(),
        Some(event::Kind::Clock(boundary)) => boundary
            .foreground
            .as_ref()
            .map_or(String::new(), |hit| hit.app_id.clone()),
        _ => String::new(),
    }
}

fn direct(
    fork: &PolicyBundle,
    new_edit: bool,
    prior: &RuntimeState,
    events: &[Event],
) -> Vec<Transition> {
    let mut input = CompileInput::new(fork);
    input.new_edit = new_edit;
    let compiled = compile_policy(&input);
    let mut state = prior.clone();
    let mut steps = Vec::new();
    for event in events {
        let package = package_of(event);
        let snapshot = Snapshot::new(event.at_unix_ms, 0, &package, "", true, event);
        let step = transition(fork, &compiled, &snapshot, &state);
        state = RuntimeState::decode(step.runtime_wire.as_slice()).expect("runtime");
        steps.push(step);
    }
    steps
}

#[test]
fn candidate_replaces_the_same_id_and_is_not_a_second_copy() {
    let original = bundle(vec![
        rule("reddit", REDDIT, vec![warn_step("warn")]),
        rule("maps", MAPS, vec![block_step("maps-block")]),
    ]);
    let candidate = rule("reddit", REDDIT, vec![block_step("block")]);
    let preview = request(
        "replace",
        1,
        SimulationMode::Scenario,
        candidate,
        "reddit",
        &RuntimeState::default(),
        vec![],
    );
    let (fork, new_edit) = fork_policy(&original, &preview).expect("fork");
    let reddit: Vec<_> = fork
        .flows
        .iter()
        .filter(|flow| flow.id == "reddit")
        .collect();
    assert!(!new_edit);
    assert_eq!(reddit.len(), 1);
    assert_eq!(node_id(reddit[0]), "block");
    assert_eq!(fork.flows.len(), 2);
    assert!(fork.flows.iter().any(|flow| flow.id == "maps"));
    assert_eq!(node_id(&original.flows[0]), "warn");

    let mut added = preview.clone();
    added.replace_flow_id.clear();
    added.candidate_flow = Some(rule("extra", REDDIT, vec![block_step("extra-block")]));
    let (grown, adding) = fork_policy(&original, &added).expect("add");
    assert!(adding);
    assert_eq!(grown.flows.len(), 3);
    assert_eq!(
        grown.flows.iter().filter(|flow| flow.id == "extra").count(),
        1
    );

    let mut same_id = added.clone();
    same_id.candidate_flow = Some(rule("reddit", REDDIT, vec![block_step("fresh")]));
    let (collapsed, _) = fork_policy(&original, &same_id).expect("same id");
    assert_eq!(
        collapsed
            .flows
            .iter()
            .filter(|flow| flow.id == "reddit")
            .count(),
        1
    );
    assert_eq!(
        node_id(
            collapsed
                .flows
                .iter()
                .find(|flow| flow.id == "reddit")
                .expect("reddit")
        ),
        "fresh"
    );
}

#[test]
fn prior_runtime_bytes_are_unchanged_after_simulate() {
    let original = bundle(vec![rule("reddit", REDDIT, vec![warn_step("warn")])]);
    let prior = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "reddit".into(),
            count: 4,
            window_started_unix_ms: 0,
        }],
        ..RuntimeState::default()
    };
    let wire = prior.encode_to_vec();
    let events = vec![foreground(0, "open", REDDIT)];
    let preview = request(
        "bytes",
        8,
        SimulationMode::Now,
        rule("reddit", REDDIT, vec![block_step("block")]),
        "reddit",
        &prior,
        events.clone(),
    );
    assert_eq!(preview.runtime_wire, wire);
    let result = simulate(&original, &preview);
    assert_eq!(preview.runtime_wire, wire);
    assert_eq!(prior.encode_to_vec(), wire);
    assert_eq!(result.request_id, "bytes");
    assert_eq!(result.draft_epoch, 8);
    assert!(!result.incomplete);
    let step = result.transitions.first().expect("step");
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(step), vec!["reddit"]);
    assert_eq!(attempt_count(step, "reddit"), 5);
    let (fork, new_edit) = fork_policy(&original, &preview).expect("fork");
    assert_eq!(result.transitions, direct(&fork, new_edit, &prior, &events));
}

#[test]
fn a_block_candidate_owns_one_intent_and_a_warn_candidate_owns_a_warn_intent() {
    let original = bundle(vec![rule("reddit", REDDIT, vec![warn_step("old")])]);
    let events = vec![foreground(0, "open", REDDIT)];
    let block = request(
        "block",
        2,
        SimulationMode::Now,
        rule("reddit", REDDIT, vec![block_step("block")]),
        "reddit",
        &RuntimeState::default(),
        events.clone(),
    );
    let blocked = simulate(&original, &block);
    assert_eq!(blocked.request_id, "block");
    assert_eq!(blocked.draft_epoch, 2);
    assert!(!blocked.incomplete);
    let step = blocked.transitions.first().expect("block step");
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(block_owners(step), vec!["reddit"]);
    assert_eq!(attempt_count(step, "reddit"), 1);
    let (fork, new_edit) = fork_policy(&original, &block).expect("fork");
    assert_eq!(
        blocked.transitions,
        direct(&fork, new_edit, &RuntimeState::default(), &events)
    );

    let warn = request(
        "warn",
        2,
        SimulationMode::Now,
        rule("reddit", REDDIT, vec![warn_step("warn")]),
        "reddit",
        &RuntimeState::default(),
        events.clone(),
    );
    let warned = simulate(&original, &warn);
    let step = warned.transitions.first().expect("warn step");
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(step.effects[0].id, "reddit:warn");
    assert_eq!(block_owners(step), [] as [&str; 0]);
    assert_eq!(attempt_count(step, "reddit"), 1);
    let (fork, new_edit) = fork_policy(&original, &warn).expect("fork");
    assert_eq!(
        warned.transitions,
        direct(&fork, new_edit, &RuntimeState::default(), &events)
    );

    let unexecutable = request(
        "unexec",
        2,
        SimulationMode::Now,
        rule(
            "reddit",
            REDDIT,
            vec![ResponseStep {
                from_attempt: 1,
                node_id: "why_prompt".into(),
                action: Some(response_step::Action::WhyPrompt(WhyPromptAction::default())),
                ..ResponseStep::default()
            }],
        ),
        "reddit",
        &RuntimeState::default(),
        events.clone(),
    );
    let unexec_sim = simulate(&original, &unexecutable);
    let held = unexec_sim.transitions.first().expect("unexecutable step");
    assert_eq!(held.status(), TransitionStatus::Held);
    assert_eq!(
        held.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(block_owners(held), [] as [&str; 0]);
    assert!(held.trace.iter().any(|item| item.code == "unavailable"));
    assert_eq!(attempt_count(held, "reddit"), 0);
    let (fork, new_edit) = fork_policy(&original, &unexecutable).expect("fork");
    assert_eq!(
        unexec_sim.transitions,
        direct(&fork, new_edit, &RuntimeState::default(), &events)
    );
}

#[test]
fn simulate_now_with_redirect_and_display_filter() {
    for (action, name) in [
        (
            response_step::Action::Redirect(RedirectAction {
                target: Some(SelectorRef {
                    kind: "app".into(),
                    key: "com.example.companion".into(),
                    ..SelectorRef::default()
                }),
            }),
            "redir",
        ),
        (
            response_step::Action::DisplayFilter(DisplayFilterAction {
                grayscale: true,
                dim_percent: 50,
                mute_notifications: false,
            }),
            "filter",
        ),
    ] {
        let original = bundle(vec![rule(
            name,
            REDDIT,
            vec![ResponseStep {
                from_attempt: 1,
                node_id: name.into(),
                action: Some(action),
                ..ResponseStep::default()
            }],
        )]);
        let sim_req = request(
            &format!("sim-{name}"),
            1,
            SimulationMode::Now,
            original.flows[0].clone(),
            name,
            &RuntimeState::default(),
            vec![foreground(100, "evt-1", REDDIT)],
        );
        let sim = simulate(&original, &sim_req);
        let step = sim.transitions.first().expect("transition step");
        assert_eq!(step.status(), TransitionStatus::Applied, "{name}");
        assert_eq!(step.effects.len(), 1, "{name}");
        assert_eq!(step.effects[0].id, format!("{name}:{name}"), "{name}");
    }
}

#[test]
fn test_simulate_now_with_script_expression_schedule_and_verdicts() {
    use crate::script::compile_script_to_gate;
    use lockin_proto::policy::v1::{DelayAction, ReflectAction};

    // 2024-01-01 was a Monday.
    // 22:30 UTC on Monday 2024-01-01:
    let monday_2230 = 1_704_067_200_000 + (22 * 60 + 30) * 60_000;
    // 14:00 UTC on Monday 2024-01-01:
    let monday_1400 = 1_704_067_200_000 + (14 * 60) * 60_000;

    let gate = compile_script_to_gate("schedule(weekdays, 22:00, 24:00)").expect("compile script");

    // Ladder with Warn (attempt 1), Reflect (attempt 2), Delay (attempt 3), Block (attempt 4)
    let ladder = vec![
        ResponseStep {
            from_attempt: 1,
            node_id: "warn_step".into(),
            action: Some(response_step::Action::Warn(WarnAction::default())),
            ..ResponseStep::default()
        },
        ResponseStep {
            from_attempt: 2,
            node_id: "reflect_step".into(),
            action: Some(response_step::Action::Reflect(ReflectAction {
                seconds: 15,
            })),
            ..ResponseStep::default()
        },
        ResponseStep {
            from_attempt: 3,
            node_id: "delay_step".into(),
            action: Some(response_step::Action::Delay(DelayAction {
                seconds: 10,
                leave: 0,
            })),
            ..ResponseStep::default()
        },
        ResponseStep {
            from_attempt: 4,
            node_id: "block_step".into(),
            action: Some(response_step::Action::Block(BlockAction::default())),
            ..ResponseStep::default()
        },
    ];

    let mut candidate = rule("social_flow", REDDIT, ladder);
    candidate.gate = Some(gate);

    let bundle = bundle(vec![candidate.clone()]);

    // Simulate at 22:30 (inside window) with attempt 1 -> Warn verdict
    let sim_req_warn = request(
        "sim-warn",
        1,
        SimulationMode::Now,
        candidate.clone(),
        "social_flow",
        &RuntimeState::default(),
        vec![foreground(monday_2230, "evt-warn", REDDIT)],
    );
    let sim_warn = simulate(&bundle, &sim_req_warn);
    let step_warn = sim_warn.transitions.first().expect("warn step");
    assert_eq!(step_warn.status(), TransitionStatus::Applied);
    assert_eq!(step_warn.effects.len(), 1);
    assert_eq!(step_warn.effects[0].id, "social_flow:warn_step");

    // Simulate at 22:30 with attempt 2 -> Reflect 15s verdict
    let prior_att1 = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "social_flow".into(),
            count: 1,
            window_started_unix_ms: monday_2230 - 1000,
        }],
        ..RuntimeState::default()
    };
    let sim_req_reflect = request(
        "sim-reflect",
        1,
        SimulationMode::Now,
        candidate.clone(),
        "social_flow",
        &prior_att1,
        vec![foreground(monday_2230, "evt-reflect", REDDIT)],
    );
    let sim_reflect = simulate(&bundle, &sim_req_reflect);
    let step_reflect = sim_reflect.transitions.first().expect("reflect step");
    assert_eq!(step_reflect.status(), TransitionStatus::Applied);
    assert_eq!(step_reflect.effects.len(), 1);
    assert_eq!(step_reflect.effects[0].id, "social_flow:reflect_step");

    // Simulate at 22:30 with attempt 3 -> Delay 10s verdict
    let prior_att2 = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "social_flow".into(),
            count: 2,
            window_started_unix_ms: monday_2230 - 1000,
        }],
        ..RuntimeState::default()
    };
    let sim_req_delay = request(
        "sim-delay",
        1,
        SimulationMode::Now,
        candidate.clone(),
        "social_flow",
        &prior_att2,
        vec![foreground(monday_2230, "evt-delay", REDDIT)],
    );
    let sim_delay = simulate(&bundle, &sim_req_delay);
    let step_delay = sim_delay.transitions.first().expect("delay step");
    assert_eq!(step_delay.status(), TransitionStatus::Applied);
    assert_eq!(step_delay.effects.len(), 1);
    assert_eq!(step_delay.effects[0].id, "social_flow:delay_step");

    // Simulate at 22:30 with attempt 4 -> Block verdict
    let prior_att3 = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "social_flow".into(),
            count: 3,
            window_started_unix_ms: monday_2230 - 1000,
        }],
        ..RuntimeState::default()
    };
    let sim_req_block = request(
        "sim-block",
        1,
        SimulationMode::Now,
        candidate.clone(),
        "social_flow",
        &prior_att3,
        vec![foreground(monday_2230, "evt-block", REDDIT)],
    );
    let sim_block = simulate(&bundle, &sim_req_block);
    let step_block = sim_block.transitions.first().expect("block step");
    assert_eq!(step_block.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(step_block), vec!["social_flow"]);

    // Outside the window (14:00): schedule gate is closed, rule does not apply
    let sim_req_outside = request(
        "sim-outside",
        1,
        SimulationMode::Now,
        candidate.clone(),
        "social_flow",
        &RuntimeState::default(),
        vec![foreground(monday_1400, "evt-outside", REDDIT)],
    );
    let sim_outside = simulate(&bundle, &sim_req_outside);
    let step_outside = sim_outside.transitions.first().expect("outside step");
    assert_eq!(step_outside.effects.len(), 0);
    assert_eq!(block_owners(step_outside), [] as [&str; 0]);
}
