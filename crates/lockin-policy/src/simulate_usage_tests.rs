use std::path::PathBuf;

use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::policy::v1::{
    BlockAction, CooldownGate, EvalContext, FlowAttempts, Gate, HypotheticalUse, LadderReset,
    LoweredPoint, QuotaDirection, QuotaGate, QuotaMetric, QuotaPool, QuotaWindow, ResponseStep,
    ScheduleGate, SimulationMode, SimulationRequest, UsageCut, UsageFork, UsageObservation, gate,
    response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use super::{MAPS, REDDIT, app, block_step, bundle, foreground, rule};

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

#[test]
fn event_replay_recomputes_usage_when_the_day_changes() {
    let flow = quota("reddit", &[REDDIT], 8);
    let mut observations = Vec::new();
    let mut events = Vec::new();
    for index in 0..10 {
        let start = index * MINUTE_MS;
        observations.push(observed(REDDIT, start, 1));
        events.push(super::foreground(start, &format!("a{index}"), REDDIT));
    }
    for index in 0..5 {
        let start = DAY_MS + index * MINUTE_MS;
        observations.push(observed(REDDIT, start, 1));
        events.push(super::foreground(start, &format!("b{index}"), REDDIT));
    }
    let result = super::simulate(
        &bundle(vec![flow]),
        &SimulationRequest {
            request_id: "hours".into(),
            mode: SimulationMode::Scenario.into(),
            draft_epoch: 1,
            initial_usage: Some(UsageFork::default()),
            observations,
            events,
            ..SimulationRequest::default()
        },
    );
    assert!(!result.incomplete, "{:?}", result.diagnostics);
    assert_eq!(result.transitions.len(), 15);
    let blocked = |step: &lockin_proto::policy::v1::Transition| {
        step.effects.iter().any(|effect| effect.flow_id == "reddit")
    };
    assert!(
        blocked(&result.transitions[0]),
        "the first day is already over the limit"
    );
    assert!(result.transitions[10..].iter().all(|step| !blocked(step)));
}

#[test]
fn usage_walk_quota_crosses_two_minutes_in() {
    let start = 600_000_000;
    let result = walk(
        vec![quota("reddit", &[REDDIT], 20)],
        Some(UsageFork::default()),
        vec![observed(REDDIT, start - 18 * MINUTE_MS, 18)],
        vec![stretch(REDDIT, start, 10)],
    );
    let quota = cut(&result.lowered, UsageCut::Quota);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(quota.at_unix_ms, start + 2 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, start + 10 * MINUTE_MS);
    assert!(quota.at_unix_ms < end.at_unix_ms);
    assert_eq!(
        result
            .lowered
            .last()
            .map(lockin_proto::policy::v1::LoweredPoint::cut),
        Some(UsageCut::End)
    );
    assert!(result.lowered.iter().all(|point| {
        matches!(
            point.cut(),
            UsageCut::Start | UsageCut::Quota | UsageCut::End
        )
    }));
    assert_eq!(result.transitions.len(), result.lowered.len());
    assert!(result.transitions.len() >= 3);
}

#[test]
fn usage_walk_combined_switch_keeps_the_first_app() {
    let start = 600_000_000;
    let result = walk(
        vec![quota("budget", &[REDDIT, MAPS], 20)],
        Some(UsageFork::default()),
        vec![observed(REDDIT, start - 18 * MINUTE_MS, 18)],
        vec![stretch(MAPS, start, 10)],
    );
    let quota = cut(&result.lowered, UsageCut::Quota);
    assert_eq!(quota.at_unix_ms, start + 2 * MINUTE_MS);
    assert_eq!(
        result.lowered.last().map(|point| point.at_unix_ms),
        Some(start + 10 * MINUTE_MS)
    );
    assert!(quota.at_unix_ms < start + 10 * MINUTE_MS);
}

#[test]
fn usage_walk_cooldown_crosses_at_use_minutes() {
    let start = 600_000_000;
    let mut flow = rule("reddit", REDDIT, vec![block_step("block")]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Cooldown(CooldownGate {
            use_minutes: 5,
            wait_minutes: 1,
            ..CooldownGate::default()
        })),
        ..Gate::default()
    });
    let result = walk(
        vec![flow],
        Some(UsageFork::default()),
        vec![],
        vec![stretch(REDDIT, start, 12)],
    );
    let cooldown = cut(&result.lowered, UsageCut::Cooldown);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(cooldown.at_unix_ms, start + 5 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, start + 12 * MINUTE_MS);
    assert!(cooldown.at_unix_ms < end.at_unix_ms);
}

#[test]
fn usage_walk_schedule_boundary_inside_the_stretch() {
    let mut flow = rule("hours", REDDIT, vec![block_step("block")]);
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 0,
                end_minute: 15,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    });
    let result = walk(
        vec![flow],
        Some(UsageFork::default()),
        vec![],
        vec![stretch(REDDIT, 0, 30)],
    );
    let schedule = cut(&result.lowered, UsageCut::Schedule);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(schedule.at_unix_ms, 15 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, 30 * MINUTE_MS);
    assert!(schedule.at_unix_ms < end.at_unix_ms);
}

#[test]
fn usage_walk_reset_inside_the_stretch_then_quota() {
    let start = DAY_MS - 10 * MINUTE_MS;
    let result = walk(
        vec![quota("reddit", &[REDDIT], 20)],
        Some(UsageFork::default()),
        vec![],
        vec![stretch(REDDIT, start, 40)],
    );
    let reset = cut(&result.lowered, UsageCut::Reset);
    let quota = cut(&result.lowered, UsageCut::Quota);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(reset.at_unix_ms, DAY_MS);
    assert_eq!(quota.at_unix_ms, DAY_MS + 20 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, start + 40 * MINUTE_MS);
    assert!(reset.at_unix_ms < quota.at_unix_ms);
    assert!(quota.at_unix_ms < end.at_unix_ms);
}

#[test]
fn usage_walk_quota_crossing_before_the_day_edge_still_emits() {
    let start = DAY_MS - 6 * MINUTE_MS;
    let result = walk(
        vec![quota("reddit", &[REDDIT], 20)],
        Some(UsageFork::default()),
        vec![observed(REDDIT, start - 18 * MINUTE_MS, 18)],
        vec![stretch(REDDIT, start, 15)],
    );
    let quota_at = cut(&result.lowered, UsageCut::Quota);
    let reset = cut(&result.lowered, UsageCut::Reset);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(quota_at.at_unix_ms, start + 2 * MINUTE_MS);
    assert_eq!(reset.at_unix_ms, DAY_MS);
    assert_eq!(end.at_unix_ms, start + 15 * MINUTE_MS);
    assert!(quota_at.at_unix_ms < reset.at_unix_ms);
    assert!(reset.at_unix_ms < end.at_unix_ms);
}

#[test]
fn usage_walk_cooldown_reached_then_cleared_still_emits() {
    let start = 600_000_000;
    let mut flow = rule(
        "reddit",
        REDDIT,
        vec![ResponseStep {
            from_attempt: 1,
            node_id: "block".into(),
            action: Some(response_step::Action::Block(BlockAction {
                lockout_minutes: 60,
                ..BlockAction::default()
            })),
            ..ResponseStep::default()
        }],
    );
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Cooldown(CooldownGate {
            use_minutes: 5,
            wait_minutes: 1,
            ..CooldownGate::default()
        })),
        ..Gate::default()
    });
    let result = walk(
        vec![flow],
        Some(UsageFork::default()),
        vec![],
        vec![stretch(REDDIT, start, 12)],
    );
    let cooldown = cut(&result.lowered, UsageCut::Cooldown);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(cooldown.at_unix_ms, start + 5 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, start + 12 * MINUTE_MS);
    assert!(cooldown.at_unix_ms < end.at_unix_ms);
}

#[test]
fn usage_walk_rolling_reset_inside_the_stretch() {
    let start = 600_000_000;
    let reset_minutes = 10i32;
    let mut flow = quota("reddit", &[REDDIT], 20);
    let ladder = flow.respond.as_mut().expect("ladder");
    ladder.reset = LadderReset::Rolling.into();
    ladder.reset_minutes = reset_minutes;
    let runtime = RuntimeState {
        attempts: vec![FlowAttempts {
            flow_id: "reddit".into(),
            count: 2,
            window_started_unix_ms: start,
        }],
        ..RuntimeState::default()
    };
    let original = bundle(vec![flow.clone()]);
    let request = SimulationRequest {
        request_id: "walk".into(),
        mode: SimulationMode::Scenario.into(),
        draft_epoch: 2,
        initial_usage: Some(UsageFork::default()),
        hypothetical_use: vec![stretch(REDDIT, start, 30)],
        runtime_wire: runtime.encode_to_vec(),
        ..SimulationRequest::default()
    };
    let result = super::simulate(&original, &request);
    let restarted = start + i64::from(reset_minutes) * MINUTE_MS + 1;
    let before = attempt_count(&flow, &runtime, restarted - 1);
    let after = attempt_count(&flow, &runtime, restarted);
    assert_ne!(before, after);
    assert_eq!(after, 1);
    assert_ne!(restarted, crate::usage::next_usage_day_edge(start, 0, 0));
    let reset = cut(&result.lowered, UsageCut::Reset);
    let quota_at = cut(&result.lowered, UsageCut::Quota);
    let end = cut(&result.lowered, UsageCut::End);
    assert_eq!(reset.at_unix_ms, restarted);
    assert_eq!(quota_at.at_unix_ms, start + 20 * MINUTE_MS);
    assert_eq!(end.at_unix_ms, start + 30 * MINUTE_MS);
    assert!(reset.at_unix_ms < quota_at.at_unix_ms);
    assert!(quota_at.at_unix_ms < end.at_unix_ms);
}

fn attempt_count(flow: &lockin_proto::policy::v1::Flow, runtime: &RuntimeState, at: i64) -> i32 {
    crate::ladder::attempt(
        flow,
        &EvalContext {
            now_unix_ms: at,
            attempts: runtime.attempts.clone(),
            trusted_unix_ms: at,
            ..EvalContext::default()
        },
    )
}

#[test]
fn usage_walk_missing_usage_is_per_flow() {
    let mut quota = quota("reddit", &[REDDIT], 30);
    quota.gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: QuotaMetric::ForegroundMinutes.into(),
            window: QuotaWindow::Day.into(),
            limit: 30,
            direction: QuotaDirection::Reached.into(),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    let maps = rule("maps", MAPS, vec![block_step("maps-block")]);
    let original = bundle(vec![quota, maps]);
    let omitted = SimulationRequest {
        request_id: "missing".into(),
        mode: SimulationMode::Scenario.into(),
        draft_epoch: 1,
        events: vec![foreground(0, "open", MAPS)],
        ..SimulationRequest::default()
    };
    let missing = super::simulate(&original, &omitted);
    assert!(!missing.incomplete);
    assert!(
        missing
            .usage_unknown
            .iter()
            .any(|item| item.flow_id == "reddit" && item.code == "usage")
    );
    assert!(
        missing
            .transitions
            .iter()
            .any(|step| { step.effects.iter().any(|effect| effect.flow_id == "maps") })
    );
    assert!(
        missing
            .transitions
            .iter()
            .all(|step| { step.effects.iter().all(|effect| effect.flow_id != "reddit") })
    );

    let known_zero = SimulationRequest {
        request_id: "zero".into(),
        mode: SimulationMode::Scenario.into(),
        draft_epoch: 1,
        initial_usage: Some(UsageFork::default()),
        events: vec![foreground(0, "open", MAPS)],
        ..SimulationRequest::default()
    };
    let zero = super::simulate(&original, &known_zero);
    assert_eq!(
        zero.usage_unknown,
        [] as [lockin_proto::policy::v1::UsageUnknown; 0]
    );
    assert!(
        zero.transitions
            .iter()
            .any(|step| { step.effects.iter().any(|effect| effect.flow_id == "maps") })
    );
    assert!(
        zero.transitions
            .iter()
            .all(|step| { step.effects.iter().all(|effect| effect.flow_id != "reddit") })
    );
}

#[test]
fn usage_walk_leaves_the_directory_unchanged() {
    let previous = std::env::current_dir().expect("cwd");
    let path = std::env::temp_dir().join(format!("lockin-usage-walk-{}", std::process::id()));
    std::fs::create_dir_all(&path).expect("temp");
    let _back = Back {
        previous: previous.clone(),
        path: path.clone(),
    };
    let start = 600_000_000;
    let original = bundle(vec![quota("reddit", &[REDDIT], 20)]);
    let before_bytes = original.encode_to_vec();
    let before = names(&path);
    std::env::set_current_dir(&path).expect("enter");
    let _result = walk_on(
        &original,
        Some(UsageFork::default()),
        vec![observed(REDDIT, start - 18 * MINUTE_MS, 18)],
        vec![stretch(REDDIT, start, 10)],
    );
    std::env::set_current_dir(&previous).expect("leave");
    assert_eq!(names(&path), before);
    assert!(!path.join("policy_store.pb").exists());
    assert_eq!(original.encode_to_vec(), before_bytes);
}

fn walk(
    flows: Vec<lockin_proto::policy::v1::Flow>,
    fork: Option<UsageFork>,
    observations: Vec<UsageObservation>,
    stretches: Vec<HypotheticalUse>,
) -> lockin_proto::policy::v1::SimulationResult {
    let original = bundle(flows);
    walk_on(&original, fork, observations, stretches)
}

fn walk_on(
    original: &PolicyBundle,
    fork: Option<UsageFork>,
    observations: Vec<UsageObservation>,
    stretches: Vec<HypotheticalUse>,
) -> lockin_proto::policy::v1::SimulationResult {
    let request = SimulationRequest {
        request_id: "walk".into(),
        mode: SimulationMode::Scenario.into(),
        draft_epoch: 2,
        initial_usage: fork,
        observations,
        hypothetical_use: stretches,
        ..SimulationRequest::default()
    };
    super::simulate(original, &request)
}

fn quota(id: &str, packages: &[&str], limit: i64) -> lockin_proto::policy::v1::Flow {
    let mut flow = rule(id, packages[0], vec![block_step("block")]);
    flow.selects = packages.iter().copied().map(app).collect();
    flow.gate = Some(Gate {
        kind: Some(gate::Kind::Quota(QuotaGate {
            metric: QuotaMetric::ForegroundMinutes.into(),
            window: QuotaWindow::Day.into(),
            limit,
            direction: QuotaDirection::Reached.into(),
            pool: QuotaPool::Combined.into(),
            ..QuotaGate::default()
        })),
        ..Gate::default()
    });
    flow
}

fn observed(app_id: &str, start: i64, minutes: i64) -> UsageObservation {
    UsageObservation {
        app_id: app_id.into(),
        start_unix_ms: start,
        foreground_ms: minutes * MINUTE_MS,
    }
}

fn stretch(app_id: &str, start: i64, minutes: i32) -> HypotheticalUse {
    HypotheticalUse {
        app_id: app_id.into(),
        start_unix_ms: start,
        minutes,
    }
}

fn cut(lowered: &[LoweredPoint], kind: UsageCut) -> &LoweredPoint {
    lowered
        .iter()
        .find(|point| point.cut() == kind)
        .unwrap_or_else(|| panic!("missing {kind:?}"))
}

fn names(path: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for item in std::fs::read_dir(path).expect("read") {
        found.push(item.expect("entry").file_name().to_string_lossy().into());
    }
    found.sort();
    found
}

struct Back {
    previous: PathBuf,
    path: PathBuf,
}

impl Drop for Back {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous);
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
