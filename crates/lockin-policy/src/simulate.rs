//! Side-effect-free Now, replay, and scenario over [`crate::transition::transition`].
//!
//! The caller's bundle and runtime bytes are only read. Wakes stay on the step
//! that computed them. This file does not add them back as events.

use lockin_proto::policy::v1::{
    CompiledPolicy, Diagnostic, Event, Flow, Gate, LoweredPoint, SimulationMode, SimulationRequest,
    SimulationResult, Transition, UsageUnknown, event, gate,
};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use crate::flow_compile::{CompileInput, compile_policy};
use crate::transition::{Snapshot, transition};

#[path = "simulate_walk.rs"]
mod walk;

#[derive(Clone, Copy, Debug)]
enum Stop {
    Mode,
    Checkpoint,
    Replace,
    Runtime,
}

impl Stop {
    fn code(self) -> &'static str {
        match self {
            Stop::Mode => "mode",
            Stop::Checkpoint => "checkpoint",
            Stop::Replace => "replace",
            Stop::Runtime => "runtime",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Stop::Mode => "simulation mode is unset",
            Stop::Checkpoint => "replay has no complete checkpoint",
            Stop::Replace => "replacement flow is not in the fork",
            Stop::Runtime => "runtime bytes are not a checkpoint",
        }
    }
}

/// Fork `bundle` with the request's candidate, then run each event through `transition`.
///
/// Now copies `runtime_wire`. It does not invent usage, and it does not insert an open
/// episode the bytes did not already contain. Replay with `checkpoint_complete` false
/// returns incomplete and does not start from a zeroed runtime.
///
/// Omitted `initial_usage` is unknown for each quota or cooldown flow. A present empty
/// [`UsageFork`](lockin_proto::policy::v1::UsageFork) is a known zero. Unknown flows are
/// reported and are not run as zero minutes. Other flows still transition.
#[must_use]
pub fn simulate(bundle: &PolicyBundle, request: &SimulationRequest) -> SimulationResult {
    let mode = request.mode();
    if mode == SimulationMode::Unspecified {
        return halted(request, Stop::Mode);
    }
    if mode == SimulationMode::Replay && !request.checkpoint_complete {
        return halted(request, Stop::Checkpoint);
    }
    let (fork, _) = match fork_policy(bundle, request) {
        Ok(forked) => forked,
        Err(stop) => return halted(request, stop),
    };
    let prior = match copied_runtime(&request.runtime_wire) {
        Ok(prior) => prior,
        Err(stop) => return halted(request, stop),
    };
    let compiled = compile_fork(bundle, &fork, request.candidate_flow.as_ref());
    let diagnostics = compile_notes(&compiled);
    let usage_unknown = unknown_usage(&fork, request);
    let mut active = fork.clone();
    active
        .flows
        .retain(|flow| usage_unknown.iter().all(|item| item.flow_id != flow.id));
    let (mut transitions, prior) = if active.flows.is_empty() {
        (Vec::new(), prior)
    } else {
        match apply_events(&active, &compiled, prior, request) {
            Ok(ran) => ran,
            Err(transitions) => {
                return result(
                    request,
                    true,
                    transitions,
                    diagnostics,
                    usage_unknown,
                    Vec::new(),
                );
            }
        }
    };
    let lowered = if request.hypothetical_use.is_empty() || active.flows.is_empty() {
        Vec::new()
    } else {
        let walked = walk::lower_hypothetical_use(&active, &compiled, &prior, request);
        transitions.extend(walked.transitions);
        walked.lowered
    };
    result(
        request,
        false,
        transitions,
        diagnostics,
        usage_unknown,
        lowered,
    )
}

/// The preview is usable only when both the request id and the draft epoch are current.
/// A mismatch is [`None`]. Nothing in here applies a late result after a wait.
#[must_use]
pub fn accept_preview<'a>(
    latest_request_id: &str,
    latest_draft_epoch: i64,
    result: &'a SimulationResult,
) -> Option<&'a SimulationResult> {
    if result.request_id == latest_request_id && result.draft_epoch == latest_draft_epoch {
        Some(result)
    } else {
        None
    }
}

fn result(
    request: &SimulationRequest,
    incomplete: bool,
    transitions: Vec<Transition>,
    diagnostics: Vec<Diagnostic>,
    usage_unknown: Vec<UsageUnknown>,
    lowered: Vec<LoweredPoint>,
) -> SimulationResult {
    SimulationResult {
        request_id: request.request_id.clone(),
        draft_epoch: request.draft_epoch,
        incomplete,
        transitions,
        diagnostics,
        usage_unknown,
        lowered,
    }
}

fn halted(request: &SimulationRequest, stop: Stop) -> SimulationResult {
    result(
        request,
        true,
        Vec::new(),
        vec![note(stop.code(), stop.detail())],
        Vec::new(),
        Vec::new(),
    )
}

fn unknown_usage(fork: &PolicyBundle, request: &SimulationRequest) -> Vec<UsageUnknown> {
    if request.initial_usage.is_some() {
        return Vec::new();
    }
    fork.flows
        .iter()
        .filter(|flow| flow_needs_usage(flow))
        .map(|flow| UsageUnknown {
            flow_id: flow.id.clone(),
            code: "usage".into(),
        })
        .collect()
}

fn note(code: &str, detail: &str) -> Diagnostic {
    Diagnostic {
        code: code.to_owned(),
        detail: detail.to_owned(),
        ..Diagnostic::default()
    }
}

/// The bool is true when the candidate id is not already in `bundle`.
/// An empty `replace_flow_id` only means add. It is not `CompileInput.new_edit`.
/// A candidate id the bundle already has replaces that row. It is not appended.
fn fork_policy(
    bundle: &PolicyBundle,
    request: &SimulationRequest,
) -> Result<(PolicyBundle, bool), Stop> {
    let mut fork = bundle.clone();
    let Some(candidate) = request.candidate_flow.clone() else {
        if request.replace_flow_id.is_empty() {
            return Ok((fork, false));
        }
        return Err(Stop::Replace);
    };
    let new_id = !bundle.flows.iter().any(|flow| flow.id == candidate.id);
    if !install(&mut fork.flows, candidate, &request.replace_flow_id) {
        return Err(Stop::Replace);
    }
    Ok((fork, new_id))
}

fn install(
    flows: &mut Vec<lockin_proto::policy::v1::Flow>,
    candidate: lockin_proto::policy::v1::Flow,
    replace_id: &str,
) -> bool {
    let id = candidate.id.clone();
    let keep = if replace_id.is_empty() {
        if let Some(index) = flows.iter().position(|flow| flow.id == id) {
            flows[index] = candidate;
            index
        } else {
            flows.push(candidate);
            flows.len() - 1
        }
    } else {
        let Some(index) = flows.iter().position(|flow| flow.id == replace_id) else {
            return false;
        };
        flows[index] = candidate;
        index
    };
    // Walk downward so the kept row is not removed when an earlier duplicate shifts it.
    let mut index = flows.len();
    while index > 0 {
        index -= 1;
        if index != keep && flows[index].id == id {
            flows.remove(index);
        }
    }
    true
}

fn copied_runtime(bytes: &[u8]) -> Result<RuntimeState, Stop> {
    if bytes.is_empty() {
        return Ok(RuntimeState::default());
    }
    RuntimeState::decode(bytes).map_err(|_error| Stop::Runtime)
}

fn compile(bundle: &PolicyBundle, new_edit: bool) -> CompiledPolicy {
    let mut input = CompileInput::new(bundle);
    input.new_edit = new_edit;
    compile_policy(&input)
}

/// Untouched flows, and a candidate that replaces an id already in `original`, compile with
/// `new_edit` false. A candidate whose id is not in `original` compiles alone with `new_edit`
/// true, and that one [`CompiledFlow`](lockin_proto::policy::v1::CompiledFlow) is spliced in.
fn compile_fork(
    original: &PolicyBundle,
    fork: &PolicyBundle,
    candidate: Option<&Flow>,
) -> CompiledPolicy {
    let Some(candidate) = candidate else {
        return compile(fork, false);
    };
    if original.flows.iter().any(|flow| flow.id == candidate.id) {
        return compile(fork, false);
    }
    let mut stored = fork.clone();
    stored.flows.retain(|flow| flow.id != candidate.id);
    let mut compiled = compile(&stored, false);
    let mut alone = fork.clone();
    alone.flows.clear();
    alone.flows.push(candidate.clone());
    let fresh = compile(&alone, true);
    let Some(added) = fresh
        .flows
        .into_iter()
        .find(|item| item.flow_id == candidate.id)
    else {
        return compiled;
    };
    let mut flows = Vec::with_capacity(fork.flows.len());
    for flow in &fork.flows {
        if flow.id == added.flow_id {
            flows.push(added.clone());
        } else if let Some(item) = compiled.flows.iter().find(|item| item.flow_id == flow.id) {
            flows.push(item.clone());
        }
    }
    compiled.flows = flows;
    compiled
}

fn flow_needs_usage(flow: &Flow) -> bool {
    flow.gate.as_ref().is_some_and(gate_needs_usage)
        || flow.respond.as_ref().is_some_and(|ladder| {
            ladder
                .steps
                .iter()
                .any(|step| step.gate.as_ref().is_some_and(gate_needs_usage))
        })
}

/// A quota sums the snapshot. A cooldown compares session minutes. An empty slice is not zero.
fn gate_needs_usage(gate: &Gate) -> bool {
    match gate.kind.as_ref() {
        Some(gate::Kind::Quota(_) | gate::Kind::Cooldown(_)) => true,
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            list.gates.iter().any(gate_needs_usage)
        }
        Some(gate::Kind::Negate(inner)) => gate_needs_usage(inner),
        _ => false,
    }
}

fn compile_notes(compiled: &CompiledPolicy) -> Vec<Diagnostic> {
    let mut notes = compiled.diagnostics.clone();
    for flow in &compiled.flows {
        notes.extend(flow.diagnostics.iter().cloned());
    }
    notes
}

fn apply_events(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    mut prior: RuntimeState,
    request: &SimulationRequest,
) -> Result<(Vec<Transition>, RuntimeState), Vec<Transition>> {
    let mut steps = Vec::with_capacity(request.events.len());
    // Observations are not clipped to the event time, so one fold covers every
    // event in the same usage day, clock hour, and 5-minute bucket. Hypothetical
    // stretches are clipped to the exact instant and cannot share that fold.
    let share_folds = request.hypothetical_use.is_empty();
    let mut shared_key: Option<(i64, i64, i64)> = None;
    let mut shared: Vec<lockin_proto::policy::v1::UsageCounter> = Vec::new();
    for event in &request.events {
        let package = foreground_package(event);
        // Counters come from observations folded at this instant. UsageFork.counters
        // are not added. Open episodes stay the copied rows.
        if !share_folds {
            shared = walk::counters_at(request, event.at_unix_ms);
        } else if let Some(fork) = request.initial_usage.as_ref() {
            let key = crate::usage::counter_window_key(
                event.at_unix_ms,
                fork.utc_offset_minutes,
                fork.day_starts_minute,
            );
            if shared_key != Some(key) {
                shared = walk::counters_at(request, event.at_unix_ms);
                shared_key = Some(key);
            }
        } else if shared_key.is_none() {
            shared.clear();
            shared_key = Some((0, 0, 0));
        }
        let mut snapshot = snapshot_of(event, &package);
        snapshot.usage = &shared;
        if let Some(fork) = request.initial_usage.as_ref() {
            snapshot.utc_offset_minutes = fork.utc_offset_minutes;
            snapshot.day_starts_minute = fork.day_starts_minute;
        }
        let step = transition(bundle, compiled, &snapshot, &prior);
        let decoded = RuntimeState::decode(step.runtime_wire.as_slice());
        steps.push(step);
        match decoded {
            Ok(next) => prior = next,
            Err(_error) => return Err(steps),
        }
    }
    Ok((steps, prior))
}

fn snapshot_of<'a>(event: &'a Event, package: &'a str) -> Snapshot<'a> {
    Snapshot::new(event.at_unix_ms, 0, package, "", true, event)
}

fn foreground_package(event: &Event) -> String {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => hit.app_id.clone(),
        Some(event::Kind::Clock(boundary)) => boundary
            .foreground
            .as_ref()
            .map_or(String::new(), |hit| hit.app_id.clone()),
        _ => String::new(),
    }
}

#[cfg(test)]
#[path = "simulate_tests.rs"]
mod tests;
