//! Night pass engine. Budget, dead window, and lease minting live here.
//!
//! The pass state is `policy_night_runtime.pb`, next to the policy bundle. A lease
//! is minted only from a verified buddy quorum (`LBP1` proof, same rules as the
//! protection proof) or from the offline wait and typed line, which this file checks
//! itself. Plan settings come from the stored bundle and time comes from the
//! trusted clock anchor, so the caller supplies neither. Flutter never writes this
//! file. Active leases reach the policy engine through [`active_grants`].

use std::path::Path;

use prost::Message;

use lockin_proto::commitment::v1::{
    BarrierStack, Grant, GrantRequest, GrantScope, NightPassGrant, grant_scope, unlock_path,
};
use lockin_proto::night::v1::{NightPlan, NightRuntime, NightState, PassEligibility, PassLease};
use lockin_proto::sync::v1::PolicyBundle;

use crate::protection::buddy_needed;
use crate::protection_buddy::{load_trusted, verified_buddies};
use crate::{CoreError, decode_error};

const RUNTIME_NAME: &str = "policy_night_runtime.pb";
const SEALED_RUNTIME_NAME: &str = "policy_night_runtime.sealed";
const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 1_440;
const DAY_MS: i64 = DAY_MINUTES * MINUTE_MS;

/// Encoded [`PassEligibility`] for `plan_id` at the trusted instant. Reads only.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `no_clock` or `no_plan` when the trusted
/// clock or the stored night plan is missing.
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when a file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_check_eligibility(files_dir: String, plan_id: String) -> Result<Vec<u8>, CoreError> {
    let plan = stored_plan(&files_dir, &plan_id)?;
    let (now, offset) = trusted_now(&files_dir)?;
    if let Err(reason) = active_occurrence(&files_dir, &plan, now, offset) {
        return Ok(PassEligibility {
            reason: reason.to_owned(),
            ..PassEligibility::default()
        }
        .encode_to_vec());
    }
    let runtime = read_decoded(&files_dir)?;
    let state = current_state(&runtime, &plan, now, offset);
    Ok(assess(&plan, &state, now).encode_to_vec())
}

/// Mints one night-pass lease and records it. Returns an encoded [`PassLease`].
///
/// `buddy_proof` is an `LBP1` proof of a quorum of signed approvals for a night
/// request on this plan. When it is empty, `offline_typed` must match the offline
/// typed line once the offline wait has run after the relay went down. The grant
/// length is the smallest of `requested_minutes`, the approval or offline cap, the
/// per-pass limit, and the budget left.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with a stable reason token when the lease is
/// refused. Tokens include `no_clock`, `no_plan`, `not_eligible`, `no_approval`,
/// `already_used`, `wrong_plan`, `wrong_typed`, `relay_up`, `offline_not_open`,
/// `offline_wait`, `minutes`, and the eligibility reasons.
/// Returns [`CoreError::Store`] when the runtime cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_request_lease(
    files_dir: String,
    plan_id: String,
    buddy_proof: Vec<u8>,
    offline_typed: String,
    requested_minutes: i32,
    reason: String,
) -> Result<Vec<u8>, CoreError> {
    let plan = stored_plan(&files_dir, &plan_id)?;
    let (now, offset) = trusted_now(&files_dir)?;
    let occurrence = active_occurrence(&files_dir, &plan, now, offset).map_err(refused)?;
    if requested_minutes <= 0 {
        return Err(refused("minutes"));
    }
    let mut runtime = read_decoded(&files_dir)?;
    let mut state = current_state(&runtime, &plan, now, offset);
    let assessed = assess(&plan, &state, now);
    if !assessed.eligible {
        return Err(refused(&assessed.reason));
    }
    let per_pass = plan.passes.clone().unwrap_or_default().minutes_per_pass;
    let budget_left = assessed.budget_remaining_minutes;
    let (grant, cap) = if buddy_proof.is_empty() {
        let grant = offline_grant(&files_dir, &plan, &offline_typed, now, &reason)?;
        (grant, requested_minutes)
    } else {
        buddy_grant(&files_dir, &plan, &buddy_proof, &runtime, now)?
    };
    let minutes = requested_minutes.min(cap).min(per_pass).min(budget_left);
    if minutes <= 0 {
        return Err(refused("minutes"));
    }
    let mut grant = grant;
    grant.ends_at_unix_ms = (now + i64::from(minutes) * MINUTE_MS)
        .min(occurrence.map_or(i64::MAX, |o| o.ends_at_unix_ms));

    state.passes_used += 1;
    state.budget_used_minutes += minutes;
    state.pass_ends_at_unix_ms = grant.ends_at_unix_ms;
    let dead = plan.passes.clone().unwrap_or_default().dead_minutes;
    if dead > 0 {
        state.dead_until_unix_ms = grant.ends_at_unix_ms + i64::from(dead) * MINUTE_MS;
    }
    runtime.state = Some(state);
    runtime.grants.push(grant.clone());
    write_runtime(&files_dir, &runtime)?;

    Ok(PassLease {
        grant_id: grant.id.clone(),
        plan_id,
        starts_at_unix_ms: grant.starts_at_unix_ms,
        ends_at_unix_ms: grant.ends_at_unix_ms,
        granted_minutes: minutes,
        reason: grant.reason,
    }
    .encode_to_vec())
}

/// Encoded [`PassLease`] for every night pass active at the trusted instant.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `no_clock` when the trusted clock is missing.
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_active_leases(files_dir: String) -> Result<Vec<Vec<u8>>, CoreError> {
    let (now, _) = trusted_now(&files_dir)?;
    Ok(active_night_grants(&files_dir, now)?
        .into_iter()
        .map(|grant| {
            let plan_id = night_plan_id(&grant).unwrap_or_default().to_owned();
            PassLease {
                grant_id: grant.id,
                plan_id,
                starts_at_unix_ms: grant.starts_at_unix_ms,
                ends_at_unix_ms: grant.ends_at_unix_ms,
                granted_minutes: i32::try_from(
                    (grant.ends_at_unix_ms - grant.starts_at_unix_ms) / MINUTE_MS,
                )
                .unwrap_or(i32::MAX),
                reason: grant.reason,
            }
            .encode_to_vec()
        })
        .collect())
}

/// Drops the night-pass leases for `plan_id`. Removal only. A disabled plan keeps none.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn drop_night_grants(files_dir: String, plan_id: String) -> Result<Vec<u8>, CoreError> {
    let mut runtime = read_decoded(&files_dir)?;
    runtime
        .grants
        .retain(|grant| night_plan_id(grant) != Some(plan_id.as_str()));
    write_runtime(&files_dir, &runtime)?;
    Ok(runtime.encode_to_vec())
}

/// Night-pass grants active at `now`. The policy engine reads these as `EvalContext::grants`.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read.
pub(crate) fn active_night_grants(files_dir: &str, now: i64) -> Result<Vec<Grant>, CoreError> {
    Ok(read_decoded(files_dir)?
        .grants
        .into_iter()
        .filter(|grant| {
            night_plan_id(grant).is_some()
                && grant.starts_at_unix_ms <= now
                && now < grant.ends_at_unix_ms
        })
        .collect())
}

/// Active pass grants at `now` (both night-pass and general-pass grants).
/// The policy engine reads these as `EvalContext::grants`.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when the runtime cannot be read.
pub(crate) fn active_grants(files_dir: &str, now: i64) -> Result<Vec<Grant>, CoreError> {
    let mut grants = active_night_grants(files_dir, now)?;
    if let Ok(general) = crate::pass_runtime::active_general_grants(files_dir, now) {
        grants.extend(general);
    }
    Ok(grants)
}

fn assess(plan: &NightPlan, state: &NightState, now: i64) -> PassEligibility {
    let budget = plan.passes.clone().unwrap_or_default();
    let passes_remaining = (budget.passes_per_night - state.passes_used).max(0);
    let budget_remaining = if budget.budget_minutes > 0 {
        (budget.budget_minutes - state.budget_used_minutes).max(0)
    } else {
        i32::MAX
    };
    let reason = if !plan.enabled {
        "night_off"
    } else if now < state.dead_until_unix_ms {
        "dead_window"
    } else if passes_remaining == 0 {
        "no_passes"
    } else if budget_remaining == 0 {
        "budget"
    } else {
        ""
    };
    PassEligibility {
        eligible: reason.is_empty(),
        reason: reason.to_owned(),
        max_minutes: budget.minutes_per_pass.min(budget_remaining),
        passes_remaining,
        budget_remaining_minutes: budget_remaining,
    }
}

fn active_occurrence(
    files_dir: &str,
    plan: &NightPlan,
    now: i64,
    offset: i32,
) -> Result<Option<lockin_proto::night::v1::NightOccurrence>, &'static str> {
    if plan.device_setup.is_none() {
        return Ok(None);
    }
    let occurrence = lockin_policy::night_occurrence(plan, now, offset)
        .filter(|o| o.starts_at_unix_ms <= now)
        .ok_or("night_off")?;
    if crate::night_contract::is_disarmed(files_dir, &occurrence) {
        return Err("night_off");
    }
    Ok(Some(occurrence))
}

fn buddy_grant(
    files_dir: &str,
    plan: &NightPlan,
    proof: &[u8],
    runtime: &NightRuntime,
    now: i64,
) -> Result<(Grant, i32), CoreError> {
    let unlock = plan
        .passes
        .clone()
        .unwrap_or_default()
        .unlock
        .unwrap_or_default();
    let trusted = load_trusted(files_dir);
    let verified = verified_buddies(
        proof,
        buddy_needed(&unlock),
        &trusted,
        is_night_pass_request,
    )
    .ok_or_else(|| refused("no_approval"))?;
    if night_plan_of_request(&verified.request) != Some(plan.id.as_str()) {
        return Err(refused("wrong_plan"));
    }
    let request_id = verified.request.id.clone();
    if runtime
        .grants
        .iter()
        .any(|grant| grant.request_id == request_id)
    {
        return Err(refused("already_used"));
    }
    let grant = Grant {
        id: format!("grant-{request_id}"),
        scope: Some(night_scope(&plan.id)),
        starts_at_unix_ms: now,
        passed_path_ids: vec!["buddy".to_owned()],
        reason: verified.request.reason.clone(),
        request_id,
        ..Grant::default()
    };
    Ok((grant, verified.minutes))
}

fn offline_grant(
    files_dir: &str,
    plan: &NightPlan,
    typed: &str,
    now: i64,
    reason: &str,
) -> Result<Grant, CoreError> {
    let unlock = plan
        .passes
        .clone()
        .unwrap_or_default()
        .unlock
        .unwrap_or_default();
    let offline = unlock
        .offline
        .as_ref()
        .ok_or_else(|| refused("no_offline"))?;
    let phrase = offline_phrase(offline);
    if !offline_shape_ok(offline) {
        return Err(refused("offline_shape"));
    }
    if typed != phrase {
        return Err(refused("wrong_typed"));
    }
    let lost = crate::relay_note::lost_at(files_dir)?;
    if lost <= 0 {
        return Err(refused("relay_up"));
    }
    let open_at = lost.saturating_add(i64::from(unlock.offline_after_minutes) * MINUTE_MS);
    if now < open_at {
        return Err(refused("offline_not_open"));
    }
    let wait = offline_wait_minutes(offline);
    if now < open_at.saturating_add(i64::from(wait) * MINUTE_MS) {
        return Err(refused("offline_wait"));
    }
    Ok(Grant {
        id: format!("pass-offline-{now}"),
        scope: Some(night_scope(&plan.id)),
        starts_at_unix_ms: now,
        passed_path_ids: offline.paths.iter().map(|path| path.id.clone()).collect(),
        reason: reason.to_owned(),
        ..Grant::default()
    })
}

/// One wait path and one typed-text path, and nothing else.
fn offline_shape_ok(offline: &BarrierStack) -> bool {
    let waits = offline.paths.iter().filter(|path| is_wait(path)).count();
    let typed = offline.paths.iter().filter(|path| is_typed(path)).count();
    waits == 1 && typed == 1 && offline.paths.len() == 2 && !offline_phrase(offline).is_empty()
}

fn offline_phrase(offline: &BarrierStack) -> &str {
    offline
        .paths
        .iter()
        .find_map(|path| match &path.kind {
            Some(unlock_path::Kind::TypedText(text)) => Some(text.custom.as_str()),
            _ => None,
        })
        .unwrap_or_default()
}

fn offline_wait_minutes(offline: &BarrierStack) -> i32 {
    offline
        .paths
        .iter()
        .find_map(|path| match &path.kind {
            Some(unlock_path::Kind::Wait(wait)) => Some(wait.minutes),
            _ => None,
        })
        .unwrap_or(0)
}

fn is_wait(path: &lockin_proto::commitment::v1::UnlockPath) -> bool {
    matches!(path.kind, Some(unlock_path::Kind::Wait(_)))
}

fn is_typed(path: &lockin_proto::commitment::v1::UnlockPath) -> bool {
    matches!(path.kind, Some(unlock_path::Kind::TypedText(_)))
}

fn is_night_pass_request(request: &GrantRequest) -> bool {
    night_plan_of_request(request).is_some()
}

fn night_plan_of_request(request: &GrantRequest) -> Option<&str> {
    match request.scope.as_ref().and_then(|scope| scope.kind.as_ref()) {
        Some(grant_scope::Kind::NightPass(pass)) => Some(pass.night_plan_id.as_str()),
        _ => None,
    }
}

fn night_plan_id(grant: &Grant) -> Option<&str> {
    match grant.scope.as_ref().and_then(|scope| scope.kind.as_ref()) {
        Some(grant_scope::Kind::NightPass(pass)) => Some(pass.night_plan_id.as_str()),
        _ => None,
    }
}

fn night_scope(plan_id: &str) -> GrantScope {
    GrantScope {
        kind: Some(grant_scope::Kind::NightPass(NightPassGrant {
            night_plan_id: plan_id.to_owned(),
        })),
    }
}

/// The night the pass count belongs to. A new night starts the counts over.
fn current_state(runtime: &NightRuntime, plan: &NightPlan, now: i64, offset: i32) -> NightState {
    let day = if plan.device_setup.is_some() {
        lockin_policy::night_occurrence(plan, now, offset).map(|night| night.local_start_day)
    } else {
        None
    }
    .unwrap_or_else(|| night_started_epoch_day(plan, now, offset));
    let stored = runtime.state.unwrap_or_default();
    if stored.night_of_epoch_day == day {
        return stored;
    }
    NightState {
        night_of_epoch_day: day,
        ..NightState::default()
    }
}

/// Port of the Dart night clock. A window that crosses midnight stays on the evening it started.
fn night_started_epoch_day(plan: &NightPlan, now: i64, offset: i32) -> i64 {
    let local = now + i64::from(offset) * MINUTE_MS;
    let day = local.div_euclid(DAY_MS);
    let minute = local.rem_euclid(DAY_MS) / MINUTE_MS;
    let start = (i64::from(plan.lights_out_minute) - i64::from(plan.wind_down_minutes))
        .rem_euclid(DAY_MINUTES);
    let wake = i64::from(plan.wake_minute);
    let shift = if start > wake {
        -i64::from(minute < wake)
    } else {
        i64::from(minute >= wake)
    };
    day + shift
}

fn stored_plan(files_dir: &str, plan_id: &str) -> Result<NightPlan, CoreError> {
    let bytes = crate::policy_store::stored_bundle(Path::new(files_dir))
        .map_err(|error| CoreError::Store {
            reason: error.to_string(),
        })?
        .unwrap_or_default();
    let bundle = PolicyBundle::decode(bytes.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let plan = bundle
        .night_plans
        .iter()
        .find(|plan| plan.id == plan_id)
        .ok_or_else(|| refused("no_plan"))?;
    if let Some(setup) = &plan.device_setup
        && setup.device_id != crate::sync_bridge::sync_device_id(files_dir.to_owned())?
    {
        return Err(refused("wrong_plan"));
    }
    lockin_policy::effective_night_plan(&bundle.night_plans, plan).ok_or_else(|| refused("no_plan"))
}

fn trusted_now(files_dir: &str) -> Result<(i64, i32), CoreError> {
    let clock = crate::clock::anchored_clock(files_dir).ok_or_else(|| refused("no_clock"))?;
    if clock.instant_unix_ms <= 0 {
        return Err(refused("no_clock"));
    }
    Ok((clock.instant_unix_ms, clock.offset_minutes.unwrap_or(0)))
}

fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}

fn read_decoded(files_dir: &str) -> Result<NightRuntime, CoreError> {
    let sealed_path = Path::new(files_dir).join(SEALED_RUNTIME_NAME);
    match std::fs::read(&sealed_path) {
        Ok(bytes) if bytes.is_empty() => return Ok(NightRuntime::default()),
        Ok(bytes) => {
            let unsealed =
                crate::pass_store::pass_store_unseal(files_dir.to_owned(), bytes, Vec::new())?;
            if unsealed.is_empty() {
                return Ok(NightRuntime::default());
            }
            return NightRuntime::decode(unsealed.as_slice())
                .map_err(|error| decode_error("NightRuntime", &error));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(CoreError::Store {
                reason: err.to_string(),
            });
        }
    }

    let legacy_path = Path::new(files_dir).join(RUNTIME_NAME);
    let bytes = match std::fs::read(&legacy_path) {
        Ok(bytes) if bytes.is_empty() => return Ok(NightRuntime::default()),
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(NightRuntime::default());
        }
        Err(err) => {
            return Err(CoreError::Store {
                reason: err.to_string(),
            });
        }
    };
    NightRuntime::decode(bytes.as_slice()).map_err(|error| decode_error("NightRuntime", &error))
}

/// Encoded [`NightRuntime`] from `policy_night_runtime.sealed` (or legacy `pb`). Read only.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the file is not a night runtime.
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_night_runtime(files_dir: String) -> Result<Vec<u8>, CoreError> {
    Ok(read_decoded(&files_dir)?.encode_to_vec())
}

pub(crate) fn write_runtime(files_dir: &str, runtime: &NightRuntime) -> Result<(), CoreError> {
    let raw = runtime.encode_to_vec();
    let sealed = crate::pass_store::pass_store_seal(files_dir.to_owned(), raw, Vec::new())?;

    let sealed_path = Path::new(files_dir).join(SEALED_RUNTIME_NAME);
    if let Some(parent) = sealed_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| CoreError::Store {
            reason: err.to_string(),
        })?;
    }
    let tmp = sealed_path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, sealed).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    std::fs::rename(&tmp, &sealed_path).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;

    let legacy_path = Path::new(files_dir).join(RUNTIME_NAME);
    if legacy_path.exists() {
        let _ = std::fs::remove_file(legacy_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(lights_out: i32, wake: i32, wind_down: i32) -> NightPlan {
        NightPlan {
            id: "night".into(),
            enabled: true,
            lights_out_minute: lights_out,
            wake_minute: wake,
            wind_down_minutes: wind_down,
            passes: Some(lockin_proto::night::v1::PassBudget {
                passes_per_night: 2,
                minutes_per_pass: 30,
                budget_minutes: 45,
                dead_minutes: 15,
                ..Default::default()
            }),
            ..NightPlan::default()
        }
    }

    #[test]
    fn an_exhausted_budget_or_pass_count_is_not_eligible() {
        let plan = plan(22 * 60, 7 * 60, 0);
        let fresh = NightState::default();
        assert!(assess(&plan, &fresh, 1_000).eligible);
        let spent = NightState {
            passes_used: 1,
            budget_used_minutes: 30,
            ..NightState::default()
        };
        let left = assess(&plan, &spent, 1_000);
        assert!(left.eligible);
        assert_eq!(left.budget_remaining_minutes, 15);
        assert_eq!(left.max_minutes, 15);
        let over = NightState {
            passes_used: 2,
            ..NightState::default()
        };
        assert_eq!(assess(&plan, &over, 1_000).reason, "no_passes");
        let budget = NightState {
            passes_used: 1,
            budget_used_minutes: 45,
            ..NightState::default()
        };
        assert_eq!(assess(&plan, &budget, 1_000).reason, "budget");
    }

    #[test]
    fn the_dead_window_refuses_until_it_ends() {
        let plan = plan(22 * 60, 7 * 60, 0);
        let state = NightState {
            passes_used: 1,
            dead_until_unix_ms: 5_000,
            ..NightState::default()
        };
        assert_eq!(assess(&plan, &state, 4_999).reason, "dead_window");
        assert!(assess(&plan, &state, 5_000).eligible);
    }

    #[test]
    fn a_disabled_plan_is_not_eligible() {
        let mut plan = plan(22 * 60, 7 * 60, 0);
        plan.enabled = false;
        assert_eq!(
            assess(&plan, &NightState::default(), 1_000).reason,
            "night_off"
        );
    }

    #[test]
    fn a_new_night_starts_the_counts_over() {
        let plan = plan(22 * 60, 7 * 60, 0);
        let evening = night_started_epoch_day(&plan, 23 * 60 * MINUTE_MS, 0);
        let after_midnight = night_started_epoch_day(&plan, 2 * 60 * MINUTE_MS + DAY_MS, 0);
        assert_eq!(evening, after_midnight, "still the same night");
        let morning = night_started_epoch_day(&plan, 8 * 60 * MINUTE_MS + DAY_MS, 0);
        assert_ne!(evening, morning, "after wake is the next night");
        let runtime = NightRuntime {
            state: Some(NightState {
                night_of_epoch_day: evening,
                passes_used: 2,
                ..NightState::default()
            }),
            grants: Vec::new(),
        };
        assert_eq!(
            current_state(&runtime, &plan, 8 * 60 * MINUTE_MS + DAY_MS, 0).passes_used,
            0
        );
        assert_eq!(
            current_state(&runtime, &plan, 23 * 60 * MINUTE_MS, 0).passes_used,
            2
        );
    }

    #[test]
    fn an_offline_stack_must_be_one_wait_and_one_typed_line() {
        let typed = unlock_path_typed("I still want this open.");
        let wait = unlock_path_wait(5);
        let good = BarrierStack {
            paths: vec![wait.clone(), typed.clone()],
            ..BarrierStack::default()
        };
        assert!(offline_shape_ok(&good));
        assert_eq!(offline_wait_minutes(&good), 5);
        assert_eq!(offline_phrase(&good), "I still want this open.");
        let two_waits = BarrierStack {
            paths: vec![wait.clone(), wait],
            ..BarrierStack::default()
        };
        assert!(!offline_shape_ok(&two_waits));
    }

    fn unlock_path_typed(text: &str) -> lockin_proto::commitment::v1::UnlockPath {
        lockin_proto::commitment::v1::UnlockPath {
            kind: Some(unlock_path::Kind::TypedText(
                lockin_proto::commitment::v1::TypedTextPath {
                    custom: text.into(),
                    ..Default::default()
                },
            )),
            ..Default::default()
        }
    }

    fn unlock_path_wait(minutes: i32) -> lockin_proto::commitment::v1::UnlockPath {
        lockin_proto::commitment::v1::UnlockPath {
            kind: Some(unlock_path::Kind::Wait(
                lockin_proto::commitment::v1::WaitPath { minutes },
            )),
            ..Default::default()
        }
    }

    use lockin_proto::commitment::v1::BarrierStack as Stack;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, EvalContext, Event, Flow, HitSource, Profile, ResponseLadder, ResponseStep,
        SelectorHit, Transition, TransitionStatus, event, response_step,
    };
    use lockin_proto::sync::v1::PolicyStore;

    const NOW: i64 = 1_700_000_000_000;
    const REDDIT: &str = "com.reddit.frontpage";
    const PHRASE: &str = "I still want this open.";

    struct ClockGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    impl Drop for ClockGuard {
        fn drop(&mut self) {
            crate::clock::set_test_elapsed(None);
        }
    }

    fn scratch(name: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "lockin-night-engine-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        path.to_str().expect("utf8").to_owned()
    }

    /// Anchors the trusted clock at `at`. Moving the test elapsed moves the instant.
    fn anchor(dir: &str, at: i64) -> ClockGuard {
        let guard = crate::clock::clock_test_guard();
        crate::clock::set_test_elapsed(Some(1_000));
        crate::clock::note_clock(dir.to_owned(), at, 1_000, 1, 0, false, 0).expect("anchor");
        ClockGuard(guard)
    }

    fn move_clock(at: i64) {
        crate::clock::set_test_elapsed(Some(1_000 + (at - NOW)));
    }

    fn night(passes: i32, minutes: i32, budget: i32, dead: i32, offline: bool) -> NightPlan {
        let unlock = offline.then(|| Stack {
            offline: Some(Box::new(Stack {
                paths: vec![wait_path(0), typed_path(PHRASE)],
                ..Stack::default()
            })),
            offline_after_minutes: 0,
            ..Stack::default()
        });
        NightPlan {
            id: "night".into(),
            enabled: true,
            profile_id: "p".into(),
            passes: Some(lockin_proto::night::v1::PassBudget {
                passes_per_night: passes,
                minutes_per_pass: minutes,
                budget_minutes: budget,
                dead_minutes: dead,
                unlock,
                ..Default::default()
            }),
            ..NightPlan::default()
        }
    }

    fn wait_path(minutes: i32) -> lockin_proto::commitment::v1::UnlockPath {
        lockin_proto::commitment::v1::UnlockPath {
            kind: Some(unlock_path::Kind::Wait(
                lockin_proto::commitment::v1::WaitPath { minutes },
            )),
            ..Default::default()
        }
    }

    fn typed_path(text: &str) -> lockin_proto::commitment::v1::UnlockPath {
        lockin_proto::commitment::v1::UnlockPath {
            kind: Some(unlock_path::Kind::TypedText(
                lockin_proto::commitment::v1::TypedTextPath {
                    custom: text.into(),
                    ..Default::default()
                },
            )),
            ..Default::default()
        }
    }

    fn seed(dir: &str, bundle: &PolicyBundle) {
        let store = PolicyStore {
            bundle_wire: bundle.encode_to_vec(),
            runtime: None,
        };
        crate::policy_store::commit(Path::new(dir), 0, 0, &store.encode_to_vec()).expect("seed");
    }

    fn only_night(plan: NightPlan) -> PolicyBundle {
        PolicyBundle {
            revision: 1,
            night_plans: vec![plan],
            ..PolicyBundle::default()
        }
    }

    fn lease(dir: &str, proof: Vec<u8>, typed: &str, minutes: i32) -> Result<PassLease, CoreError> {
        pass_request_lease(
            dir.to_owned(),
            "night".into(),
            proof,
            typed.into(),
            minutes,
            "Open one app.".into(),
        )
        .map(|bytes| PassLease::decode(bytes.as_slice()).expect("lease"))
    }

    fn refusal(result: Result<PassLease, CoreError>) -> String {
        match result {
            Err(CoreError::Transition { reason }) => reason,
            other => panic!(
                "expected a refusal, got {:?}",
                other.map(|lease| lease.grant_id)
            ),
        }
    }

    #[test]
    fn a_signed_buddy_quorum_mints_one_lease_and_a_replay_is_refused() {
        let dir = scratch("buddy");
        seed(&dir, &only_night(night(2, 30, 0, 0, false)));
        let _clock = anchor(&dir, NOW);
        let proof = crate::protection::tests::night_pass_proof(&dir, NOW);
        let granted = lease(&dir, proof.clone(), "", 30).expect("lease");
        assert_eq!(granted.granted_minutes, 30);
        assert_eq!(granted.starts_at_unix_ms, NOW);
        assert_eq!(granted.ends_at_unix_ms, NOW + 30 * MINUTE_MS);
        assert_eq!(refusal(lease(&dir, proof, "", 30)), "already_used");
        let active = pass_active_leases(dir.clone()).expect("active");
        assert_eq!(active.len(), 1);
    }

    #[test]
    fn a_buddy_lease_does_not_exceed_the_requested_duration() {
        let dir = scratch("buddy-request-cap");
        seed(&dir, &only_night(night(2, 30, 0, 0, false)));
        let _clock = anchor(&dir, NOW);
        let proof = crate::protection::tests::night_pass_proof(&dir, NOW);
        assert_eq!(
            lease(&dir, proof, "", 10).expect("lease").granted_minutes,
            10
        );
    }

    #[test]
    fn a_tampered_buddy_proof_mints_nothing() {
        let dir = scratch("tamper");
        seed(&dir, &only_night(night(2, 30, 0, 0, false)));
        let _clock = anchor(&dir, NOW);
        let mut proof = crate::protection::tests::night_pass_proof(&dir, NOW);
        let last = proof.len() - 1;
        proof[last] ^= 0xff;
        assert_eq!(refusal(lease(&dir, proof, "", 30)), "no_approval");
        assert_eq!(pass_active_leases(dir).expect("active").len(), 0);
    }

    #[test]
    fn without_a_proof_or_an_offline_stack_nothing_is_minted() {
        let dir = scratch("none");
        seed(&dir, &only_night(night(2, 30, 0, 0, false)));
        let _clock = anchor(&dir, NOW);
        assert_eq!(refusal(lease(&dir, Vec::new(), "", 30)), "no_offline");
    }

    #[test]
    fn a_missing_trusted_clock_refuses_every_lease_and_check() {
        let dir = scratch("clockless");
        seed(&dir, &only_night(night(2, 30, 0, 0, false)));
        let proof = crate::protection::tests::night_pass_proof(&dir, NOW);
        assert_eq!(refusal(lease(&dir, proof, "", 30)), "no_clock");
        assert_eq!(
            match pass_check_eligibility(dir.clone(), "night".into()) {
                Err(CoreError::Transition { reason }) => reason,
                _ => String::new(),
            },
            "no_clock"
        );
    }

    #[test]
    fn the_offline_path_waits_and_needs_the_typed_line() {
        let dir = scratch("offline");
        seed(&dir, &only_night(night(2, 30, 0, 0, true)));
        crate::relay_note::note_relay(dir.clone(), false, NOW).expect("down");
        let _clock = anchor(&dir, NOW);
        let granted = lease(&dir, Vec::new(), PHRASE, 30).expect("offline lease");
        assert_eq!(granted.granted_minutes, 30);
        assert_eq!(refusal(lease(&dir, Vec::new(), "wrong", 30)), "wrong_typed");
    }

    #[test]
    fn the_offline_path_refuses_while_the_relay_is_up() {
        let dir = scratch("relay-up");
        seed(&dir, &only_night(night(2, 30, 0, 0, true)));
        let _clock = anchor(&dir, NOW);
        assert_eq!(refusal(lease(&dir, Vec::new(), PHRASE, 30)), "relay_up");
    }

    #[test]
    fn the_runtime_caps_leases_by_budget_and_pass_count() {
        let dir = scratch("budget");
        seed(&dir, &only_night(night(3, 30, 45, 0, true)));
        crate::relay_note::note_relay(dir.clone(), false, NOW).expect("down");
        let _clock = anchor(&dir, NOW);
        assert_eq!(
            lease(&dir, Vec::new(), PHRASE, 30)
                .expect("first")
                .granted_minutes,
            30
        );
        assert_eq!(
            lease(&dir, Vec::new(), PHRASE, 30)
                .expect("second")
                .granted_minutes,
            15
        );
        assert_eq!(refusal(lease(&dir, Vec::new(), PHRASE, 30)), "budget");
    }

    #[test]
    fn the_dead_window_holds_the_next_pass_until_it_ends() {
        let dir = scratch("dead");
        seed(&dir, &only_night(night(3, 10, 0, 15, true)));
        crate::relay_note::note_relay(dir.clone(), false, NOW).expect("down");
        let _clock = anchor(&dir, NOW);
        let first = lease(&dir, Vec::new(), PHRASE, 10).expect("first");
        assert_eq!(refusal(lease(&dir, Vec::new(), PHRASE, 10)), "dead_window");
        move_clock(first.ends_at_unix_ms + 15 * MINUTE_MS);
        assert_eq!(
            lease(&dir, Vec::new(), PHRASE, 10)
                .expect("after dead")
                .granted_minutes,
            10
        );
    }

    #[test]
    fn an_active_lease_suspends_the_block_it_covers() {
        let dir = scratch("suspend");
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![Flow {
                id: "reddit".into(),
                enabled: true,
                profile_id: "p".into(),
                selects: vec![app(REDDIT)],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        node_id: "block".into(),
                        action: Some(response_step::Action::Block(BlockAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            profiles: vec![Profile {
                id: "p".into(),
                enabled: true,
                ..Profile::default()
            }],
            night_plans: vec![night(2, 30, 0, 0, false)],
            ..PolicyBundle::default()
        };
        seed(&dir, &bundle);
        let blocked = foreground(&dir);
        assert_eq!(blocked.effects.len(), 1, "no lease: the block applies");

        let _clock = anchor(&dir, NOW);
        let proof = crate::protection::tests::night_pass_proof(&dir, NOW);
        lease(&dir, proof, "", 30).expect("lease");
        let covered = foreground(&dir);
        assert!(covered.effects.is_empty(), "the lease suspends the block");
        assert_eq!(covered.status(), TransitionStatus::Applied);
    }

    fn app(package: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: package.into(),
            ..SelectorRef::default()
        }
    }

    fn foreground(dir: &str) -> Transition {
        let event = Event {
            at_unix_ms: NOW,
            event_id: format!("open-{NOW}-{}", std::process::id()),
            policy_revision: 1,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: REDDIT.into(),
                source: HitSource::Foreground.into(),
                selectors: vec![app(REDDIT)],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let context = EvalContext {
            now_unix_ms: NOW,
            trusted_unix_ms: NOW,
            device_id: "pixel".into(),
            ..EvalContext::default()
        };
        let bytes = crate::runtime::apply_event(
            dir.to_owned(),
            context.encode_to_vec(),
            event.encode_to_vec(),
            REDDIT.to_owned(),
            true,
        )
        .expect("apply");
        Transition::decode(bytes.as_slice()).expect("transition")
    }
}
