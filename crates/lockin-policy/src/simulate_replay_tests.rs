use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::policy::v1::{
    ClockBoundary, Event, Flow, FlowAttempts, Gate, QuotaDirection, QuotaGate, QuotaMetric,
    QuotaWindow, ScheduleGate, SelectorHit, SimulationMode, SimulationRequest, SimulationResult,
    Transition, TransitionStatus, event, gate,
};
use lockin_proto::sync::v1::RuntimeState;
use prost::Message;

use super::super::{accept_preview, fork_policy, simulate};
use super::{
    POLICY, REDDIT, app, attempt_count, block_owners, block_step, bundle, direct, foreground,
    request, rule, warn_step,
};

#[test]
fn replay_without_a_checkpoint_does_not_start_from_zero() {
    let original = bundle(vec![rule("reddit", REDDIT, vec![block_step("block")])]);
    let prior = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "reddit".into(),
            count: 4,
            window_started_unix_ms: 0,
        }],
        ..RuntimeState::default()
    };
    let wire = prior.encode_to_vec();
    let mut preview = request(
        "replay",
        6,
        SimulationMode::Replay,
        rule("reddit", REDDIT, vec![block_step("block")]),
        "reddit",
        &prior,
        vec![foreground(0, "open", REDDIT)],
    );
    preview.checkpoint_complete = false;
    let result = simulate(&original, &preview);
    assert!(result.incomplete);
    assert_eq!(result.request_id, "replay");
    assert_eq!(result.draft_epoch, 6);
    assert_eq!(
        result.transitions,
        [] as [lockin_proto::policy::v1::Transition; 0]
    );
    assert!(
        result.transitions.iter().all(|step| {
            let count = attempt_count(step, "reddit");
            count != 0 && count != 1
        }),
        "a fresh zero is not history"
    );
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "checkpoint")
    );
    assert_eq!(preview.runtime_wire, wire);
    assert_eq!(prior.encode_to_vec(), wire);
}

#[test]
fn an_older_preview_does_not_replace_the_newer_draft() {
    let newer = SimulationResult {
        request_id: "draft".into(),
        draft_epoch: 5,
        transitions: vec![Transition {
            event_id: "newer".into(),
            status: TransitionStatus::Applied.into(),
            ..Transition::default()
        }],
        ..SimulationResult::default()
    };
    let older_epoch = SimulationResult {
        request_id: "draft".into(),
        draft_epoch: 4,
        transitions: vec![Transition {
            event_id: "older-epoch".into(),
            ..Transition::default()
        }],
        ..SimulationResult::default()
    };
    let older_id = SimulationResult {
        request_id: "previous".into(),
        draft_epoch: 5,
        transitions: vec![Transition {
            event_id: "older-id".into(),
            ..Transition::default()
        }],
        ..SimulationResult::default()
    };
    let mut shown: Option<SimulationResult> = None;
    if let Some(preview) = accept_preview("draft", 5, &newer) {
        shown = Some(preview.clone());
    }
    assert_eq!(shown.as_ref().map(|item| item.draft_epoch), Some(5));
    assert!(accept_preview("draft", 5, &older_epoch).is_none());
    assert!(accept_preview("draft", 5, &older_id).is_none());
    if let Some(preview) = accept_preview("draft", 5, &older_epoch) {
        shown = Some(preview.clone());
    }
    if let Some(preview) = accept_preview("draft", 5, &older_id) {
        shown = Some(preview.clone());
    }
    let shown = shown.expect("newer preview");
    assert_eq!(shown.draft_epoch, 5);
    assert_eq!(shown.request_id, "draft");
    assert_eq!(shown.transitions[0].event_id, "newer");
}

#[test]
fn a_fed_back_schedule_wake_does_not_increment_again() {
    let mut candidate = rule("reddit", REDDIT, vec![block_step("block")]);
    candidate.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let original = bundle(vec![rule("reddit", REDDIT, vec![warn_step("warn")])]);
    let opened = foreground(0, "open", REDDIT);
    let first = request(
        "wake",
        9,
        SimulationMode::Scenario,
        candidate.clone(),
        "reddit",
        &RuntimeState::default(),
        vec![opened.clone()],
    );
    let started = simulate(&original, &first);
    let opening = started.transitions.first().expect("open");
    assert_eq!(opening.status(), TransitionStatus::Applied);
    assert_eq!(block_owners(opening), vec!["reddit"]);
    assert_eq!(opening.effects.len(), 1);
    assert_eq!(attempt_count(opening, "reddit"), 1);
    let wake = opening
        .wake_ups
        .iter()
        .find(|item| item.reason == "schedule")
        .expect("schedule wake");
    assert_eq!(wake.at_unix_ms, 60 * 60_000);
    assert_eq!(wake.scheduled_revision, POLICY);
    let edge = Event {
        at_unix_ms: wake.at_unix_ms,
        event_id: "wake".into(),
        policy_revision: POLICY,
        kind: Some(event::Kind::Clock(ClockBoundary {
            reason: wake.reason.clone(),
            wake_id: wake.wake_id.clone(),
            scheduled_revision: wake.scheduled_revision,
            foreground: Some(SelectorHit {
                app_id: REDDIT.into(),
                source: lockin_proto::policy::v1::HitSource::Foreground.into(),
                selectors: vec![app(REDDIT)],
                ..SelectorHit::default()
            }),
        })),
        ..Event::default()
    };
    let events = vec![opened, edge];
    let both = request(
        "wake",
        9,
        SimulationMode::Scenario,
        candidate,
        "reddit",
        &RuntimeState::default(),
        events.clone(),
    );
    let result = simulate(&original, &both);
    assert_eq!(result.transitions.len(), events.len());
    assert!(!result.incomplete);
    let followed = result.transitions.last().expect("wake step");
    assert_eq!(followed.status(), TransitionStatus::Applied);
    assert_eq!(
        followed.effects,
        [] as [lockin_proto::policy::v1::EffectIntent; 0]
    );
    assert_eq!(attempt_count(followed, "reddit"), 1);
    let (fork, new_edit) = fork_policy(&original, &both).expect("fork");
    assert_eq!(
        fork.flows.iter().filter(|flow| flow.id == "reddit").count(),
        1
    );
    assert_eq!(
        result.transitions,
        direct(&fork, new_edit, &RuntimeState::default(), &events)
    );
}

fn empty_hours(id: &str) -> Flow {
    let mut flow = rule(id, REDDIT, vec![block_step("block")]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 9 * 60,
                end_minute: 17 * 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    flow
}

#[test]
fn stored_empty_weekdays_stay_executable_when_another_flow_is_added() {
    let original = bundle(vec![
        empty_hours("hours"),
        rule("reddit", REDDIT, vec![block_step("block")]),
    ]);
    let preview = request(
        "add",
        1,
        SimulationMode::Scenario,
        rule("extra", REDDIT, vec![block_step("extra")]),
        "",
        &RuntimeState::default(),
        vec![],
    );
    let result = simulate(&original, &preview);
    assert!(!result.incomplete);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| item.code == "legacy_empty_days")
    );
    assert!(
        result
            .diagnostics
            .iter()
            .all(|item| item.code != "not_executable")
    );
    let (fork, _) = fork_policy(&original, &preview).expect("fork");
    assert_eq!(
        fork.flows.iter().filter(|flow| flow.id == "hours").count(),
        1
    );
    assert_eq!(
        fork.flows.iter().filter(|flow| flow.id == "extra").count(),
        1
    );
}

#[test]
fn a_new_empty_weekday_list_is_not_executable_when_replace_names_another_flow() {
    let original = bundle(vec![rule("reddit", REDDIT, vec![block_step("block")])]);
    let preview = request(
        "new-hours",
        2,
        SimulationMode::Scenario,
        empty_hours("hours"),
        "reddit",
        &RuntimeState::default(),
        vec![],
    );
    let result = simulate(&original, &preview);
    assert!(!result.incomplete);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|item| { item.code == "not_executable" && item.detail.contains("empty day") })
    );
    assert!(
        result
            .diagnostics
            .iter()
            .all(|item| item.code != "legacy_empty_days")
    );
    let (fork, _) = fork_policy(&original, &preview).expect("fork");
    assert_eq!(fork.flows.len(), 1);
    assert_eq!(fork.flows[0].id, "hours");
}

#[test]
fn a_reached_quota_without_usage_is_incomplete() {
    let mut flow = rule("reddit", REDDIT, vec![block_step("block")]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: QuotaMetric::ForegroundMinutes.into(),
            window: QuotaWindow::Day.into(),
            limit: 30,
            direction: QuotaDirection::Reached.into(),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    let original = bundle(vec![flow]);
    let preview = SimulationRequest {
        request_id: "quota".into(),
        mode: SimulationMode::Now.into(),
        draft_epoch: 3,
        events: vec![foreground(0, "open", REDDIT)],
        ..SimulationRequest::default()
    };
    let result = simulate(&original, &preview);
    assert!(!result.incomplete);
    assert_eq!(
        result.transitions,
        [] as [lockin_proto::policy::v1::Transition; 0]
    );
    assert!(
        result
            .transitions
            .iter()
            .all(|step| step.status() != TransitionStatus::Applied)
    );
    assert!(
        result
            .usage_unknown
            .iter()
            .any(|item| item.flow_id == "reddit" && item.code == "usage")
    );
    assert_eq!(result.request_id, "quota");
    assert_eq!(result.draft_epoch, 3);
}
