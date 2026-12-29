//! Attempt rows, open episodes, hold deadlines, and the next wake.
//!
//! A future hold deadline is left where it is. This file does not read a clock.

use std::collections::HashSet;

use lockin_proto::policy::v1::{
    ClockBoundary, CompiledPolicy, Event, FlowAttempts, Lockout, WakeUp, event,
};
use lockin_proto::sync::v1::{OpenEpisode, PolicyBundle, RuntimeState};

use super::plan::{MINUTE_MS, next_boundary, schedule_windows};

pub(super) fn clock(event: &Event) -> Option<&ClockBoundary> {
    match event.kind.as_ref() {
        Some(event::Kind::Clock(boundary)) => Some(boundary),
        _ => None,
    }
}

pub(super) fn due_wake(event: &Event, policy_revision: i64) -> Option<WakeUp> {
    let boundary = clock(event)?;
    Some(WakeUp {
        wake_id: boundary.wake_id.clone(),
        at_unix_ms: event.at_unix_ms,
        reason: boundary.reason.clone(),
        scheduled_revision: policy_revision,
    })
}

pub(super) fn next_wake(
    bundle: &PolicyBundle,
    compiled: &CompiledPolicy,
    runtime: &RuntimeState,
    now: i64,
    offset_minutes: i32,
) -> Option<i64> {
    let mut best: Option<i64> = None;
    for flow in &bundle.flows {
        let executable = compiled
            .flows
            .iter()
            .find(|item| item.flow_id == flow.id)
            .is_some_and(|item| {
                !item
                    .diagnostics
                    .iter()
                    .any(|diag| diag.code == "not_executable" || diag.code == "unavailable")
            });
        if !executable {
            continue;
        }
        if let Some(gate) = flow.gate.as_ref() {
            let mut windows = Vec::new();
            schedule_windows(gate, &mut windows);
            let day_starts = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);
            if let Some(at) = next_boundary(now, offset_minutes, day_starts, &windows) {
                best = Some(best.map_or(at, |have| have.min(at)));
            }
        }
    }
    for lockout in &runtime.lockouts {
        if lockout.until_unix_ms > now {
            let at = lockout.until_unix_ms;
            best = Some(best.map_or(at, |have| have.min(at)));
        }
    }
    best
}

pub(super) fn open_until(runtime: &RuntimeState, flow_id: &str, now: i64) -> Option<i64> {
    runtime
        .lockouts
        .iter()
        .filter(|lockout| lockout.flow_id == flow_id && lockout.until_unix_ms > now)
        .map(|lockout| lockout.until_unix_ms)
        .max()
}

/// The first stamp stands. A later event for the same hold does not move it later.
pub(super) fn keep_deadline(runtime: &mut RuntimeState, flow_id: &str, now: i64, minutes: i32) {
    if runtime
        .lockouts
        .iter()
        .any(|lockout| lockout.flow_id == flow_id && lockout.until_unix_ms > now)
    {
        return;
    }
    let until = now.saturating_add(i64::from(minutes).saturating_mul(MINUTE_MS));
    if let Some(existing) = runtime
        .lockouts
        .iter_mut()
        .find(|lockout| lockout.flow_id == flow_id)
    {
        existing.until_unix_ms = until;
        return;
    }
    runtime.lockouts.push(Lockout {
        flow_id: flow_id.to_owned(),
        until_unix_ms: until,
        ..Lockout::default()
    });
}

pub(super) fn stored_count(runtime: &RuntimeState, flow_id: &str) -> i32 {
    runtime
        .attempts
        .iter()
        .find(|row| row.flow_id == flow_id)
        .map_or(0, |row| row.count)
}

pub(super) fn write_attempt(runtime: &mut RuntimeState, flow_id: &str, count: i32, now: i64) {
    if let Some(row) = runtime
        .attempts
        .iter_mut()
        .find(|row| row.flow_id == flow_id)
    {
        if count <= 1 {
            row.window_started_unix_ms = now;
        }
        row.count = count;
        return;
    }
    runtime.attempts.push(FlowAttempts {
        flow_id: flow_id.to_owned(),
        count,
        window_started_unix_ms: now,
    });
}

pub(super) fn remember(runtime: &mut RuntimeState, flow_id: &str, package: &str, now: i64) {
    if package.is_empty()
        || runtime
            .open_episodes
            .iter()
            .any(|episode| episode.flow_id == flow_id && episode.target_key == package)
    {
        return;
    }
    runtime.open_episodes.push(OpenEpisode {
        id: flow_id.to_owned(),
        flow_id: flow_id.to_owned(),
        target_key: package.to_owned(),
        opened_at_unix_ms: now,
        ..OpenEpisode::default()
    });
}

pub(super) fn note_foreground(runtime: &mut RuntimeState, package: &str, now: i64) {
    runtime
        .open_episodes
        .retain(|episode| episode.target_key == package);
    if runtime
        .open_episodes
        .iter()
        .any(|episode| episode.flow_id.is_empty() && episode.target_key == package)
    {
        return;
    }
    runtime.open_episodes.push(OpenEpisode {
        id: "foreground".into(),
        target_key: package.to_owned(),
        opened_at_unix_ms: now,
        ..OpenEpisode::default()
    });
}

pub(super) fn distinct_ids(ids: &[String]) -> usize {
    let mut seen = HashSet::new();
    ids.iter()
        .filter(|id| !id.is_empty() && seen.insert(id.as_str()))
        .count()
}
