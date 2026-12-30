//! Turns saved alarm plans into clocks and rings.
//!
//! [`crate::bundle_store::apply_alarm_plans`] only writes `policy_alarms.pb`.
//! [`sync_alarms`] is the only writer of `alarm_runtime.pb`.

use std::path::Path;
use std::sync::Mutex;

use prost::Message;

use lockin_policy::{
    condition_met, decide, disarm, episode_may_restart, next_alarm_opening, next_static_wake,
    next_stop_clear_unix_ms, plans_from_rules, quiet_match, require_unmet,
};
use lockin_proto::alarm::v1::{
    AlarmClock, AlarmOutcome, AlarmPlan, AlarmPlans, AlarmPlay, AlarmRuntime, AlarmState, AlarmSync,
};
use lockin_proto::extension::v1::{ExternalCompanionConfig, InstalledExtension};
use lockin_proto::policy::v1::{EvalContext, Gate, gate};
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};

use crate::{CoreError, decode_error};

const ALARMS_NAME: &str = "policy_alarms.pb";
const RUNTIME_NAME: &str = "alarm_runtime.pb";
const POLICY_WAKE: &str = "policy-wake";

static SYNC: Mutex<()> = Mutex::new(());

/// Reads the saved plans and writes the next runtime state.
///
/// A new plan id starts armed with `last_fired_unix_ms` 0. An id that is still
/// in the file keeps its state, including a disarmed one. Removing an id drops
/// that state. When a disarmed plan's stop gate is clear, this starts a new
/// episode before `decide`. Clocks with a zero stamp are omitted. `plays`
/// is set only for a fire.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the plans or the bundle do not decode.
/// Returns [`CoreError::Store`] when a file cannot be read or written.
/// A missing plans file is an empty list. A missing or torn runtime file starts empty.
///
/// `foreground_package` is the app in front. Empty matches no `quiet_while` entry,
/// so a missing accessibility service rings as before.
/// A quiet foreground also gets one non-audible clock at [`next_static_wake`]
/// when that instant exists. The id is `policy-wake`. A quota with no usage
/// adds no clock. This read does not write `policy_store.pb` and does not call
/// `evaluate`.
/// `usage_counters` is an `EvalContext` whose `usage` list is the counters the
/// window path already built. Empty or undecodable usage satisfies no quota.
/// A `require` gate is the stop task (a signal or a quota). The ring ends
/// when that gate passes. A false gate does not hold the ring.
/// An enabled alarm rule with no app and no site is scheduled here too. A
/// saved plan with the same id wins. That rule is not written back to
/// `policy_alarms.pb`.
/// `usage_counters` may also carry `signals`. A missing signal does not pass
/// a gate whose `when_missing` is false.
/// This function does not query Android.
///
/// `defer_ring` records a due alarm and schedules its next clock without
/// playing. Boot, time changes, and package updates use it so a reboot does
/// not start the sound. The clock that then fires plays as usual.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_alarms(
    files_dir: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    foreground_package: String,
    usage_counters: Vec<u8>,
    defer_ring: bool,
) -> Result<Vec<u8>, CoreError> {
    let _lock = SYNC
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = Path::new(&files_dir);
    let mut plans = read_plans(dir)?;
    let previous = read_runtime(dir)?;
    let bundle = read_bundle(dir)?;
    let ctx = alarm_context(now_unix_ms, utc_offset_minutes, &usage_counters);
    for derived in plans_from_rules(&bundle, &ctx) {
        if plans.plans.iter().any(|saved| saved.id == derived.id) {
            continue;
        }
        plans.plans.push(derived);
    }

    let mut states = Vec::with_capacity(plans.plans.len());
    let mut clocks = Vec::new();
    let mut due = Vec::new();
    for plan in &plans.plans {
        if plan.id.is_empty() {
            continue;
        }
        let saved = previous
            .states
            .iter()
            .find(|state| state.plan_id == plan.id);
        let (state, clock, ring_now) =
            advance(plan, &ctx, saved, &bundle, &foreground_package, defer_ring);
        states.push(state);
        if let Some(clock) = clock {
            clocks.push(clock);
        }
        if let Some(ring_now) = ring_now {
            due.push(ring_now);
        }
    }
    if let Some(at) = policy_wake(dir, &bundle, now_unix_ms, utc_offset_minutes)? {
        clocks.push(AlarmClock {
            plan_id: POLICY_WAKE.to_owned(),
            at_unix_ms: at,
            audible: false,
        });
    }

    let mut cancelled_ids = Vec::new();
    for id in &previous.registered_ids {
        if clocks.iter().any(|clock| clock.plan_id == *id) || cancelled_ids.contains(id) {
            continue;
        }
        cancelled_ids.push(id.clone());
    }
    let registered_ids = clocks.iter().map(|clock| clock.plan_id.clone()).collect();
    write_runtime(
        dir,
        &AlarmRuntime {
            states,
            registered_ids,
        },
    )?;
    Ok(AlarmSync {
        clocks,
        plays: due,
        cancelled_ids,
    }
    .encode_to_vec())
}

/// The unlock the app ran before it asked for a disarm. The same arguments
/// [`crate::protection::request_protection_off`] takes, because the barrier is
/// checked the same way: the active commitment level decides, not the alarm.
#[derive(uniffi::Record, Debug, Clone)]
pub struct AlarmUnlock {
    pub passphrase: String,
    pub sentence: String,
    pub grant: Vec<u8>,
    pub buddy_linked: bool,
    pub now_unix_ms: i64,
    pub trusted_secret: String,
    pub utc_offset_minutes: i32,
    pub route_id: String,
    pub typed: String,
}

/// Marks one plan disarmed after its unlock barrier passes, and returns the
/// minutes still to wait.
///
/// `proof` is checked against the active commitment level exactly as lowering
/// protection is, so a wrong or missing barrier refuses with the same tokens
/// (`wrong_passphrase`, `wrong_sentence`, `wrong_typed`, `wrong_trusted_secret`,
/// `choose_route`, `nfc_required`, `qr_required`, `locked_out`, ...). A refused
/// disarm leaves the alarm armed and ringing.
///
/// A route whose last step is a wait does not disarm yet. The wait is not
/// stored, so the caller holds the screen open for those minutes and asks
/// again: every ask re-proves the barrier, so the wait can never be skipped.
/// 0 means the plan is disarmed.
///
/// Only that plan is disarmed. Other plans and the protection level are
/// untouched. The clock is cancelled by the next [`sync_alarms`]: a disarmed
/// plan schedules nothing, so its id leaves `registered_ids` and comes back in
/// `cancelled_ids` for the registrar to cancel.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `no_alarm` when `plan_id` is empty,
/// a barrier refusal, or a lowering refusal.
/// Returns [`CoreError::Store`] when the commitment or the runtime cannot be
/// read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn disarm_alarm(
    files_dir: String,
    plan_id: String,
    proof: AlarmUnlock,
) -> Result<i32, CoreError> {
    let id = plan_id.trim();
    if id.is_empty() {
        return Err(CoreError::Transition {
            reason: "no_alarm".to_owned(),
        });
    }
    let commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) = crate::protection::protection_clock(
        &commitment,
        &files_dir,
        proof.now_unix_ms,
        proof.utc_offset_minutes,
    );
    let wait = crate::protection::prove_barrier(
        &files_dir,
        &commitment,
        proof.passphrase.trim(),
        proof.sentence.trim(),
        &proof.grant,
        proof.buddy_linked,
        now,
        proof.trusted_secret.trim(),
        utc_offset_minutes,
        proof.route_id.trim(),
        proof.typed.trim(),
    )?;
    if let Some(minutes) = wait
        && minutes > 0
    {
        return Ok(minutes);
    }
    let dir = Path::new(&files_dir);
    let mut runtime = read_runtime(dir)?;
    let mut disarmed = false;
    for state in &mut runtime.states {
        if state.plan_id == id {
            *state = disarm(id, state);
            disarmed = true;
        }
    }
    if !disarmed {
        // The plan has never synced, so there is no state to flip yet.
        runtime.states.push(disarm(
            id,
            &AlarmState {
                plan_id: String::new(),
                ..AlarmState::default()
            },
        ));
    }
    write_runtime(dir, &runtime)?;
    Ok(0)
}

/// Clears an unlock-gated disarm for the plans the editor just saved.
///
/// A disarmed plan stays disarmed until it is saved again, so the save is what
/// re-arms it. Called from [`crate::edit::commit_alarm_plans`] with the plans
/// that were written.
pub(crate) fn rearm_saved(dir: &Path, plan_ids: &[String]) -> Result<(), CoreError> {
    let mut runtime = read_runtime(dir)?;
    let mut changed = false;
    for state in &mut runtime.states {
        if !state.disarmed || !plan_ids.iter().any(|id| id == &state.plan_id) {
            continue;
        }
        state.armed = true;
        state.last_fired_unix_ms = 0;
        state.disarmed = false;
        changed = true;
    }
    if changed {
        write_runtime(dir, &runtime)?;
    }
    Ok(())
}

fn alarm_context(now_unix_ms: i64, utc_offset_minutes: i32, usage_counters: &[u8]) -> EvalContext {
    let mut ctx = EvalContext {
        now_unix_ms,
        utc_offset_minutes,
        ..EvalContext::default()
    };
    if !usage_counters.is_empty()
        && let Ok(parsed) = EvalContext::decode(usage_counters)
    {
        ctx.usage = parsed.usage;
        ctx.day_starts_minute = parsed.day_starts_minute;
        ctx.signals = parsed.signals;
        ctx.device_id = parsed.device_id;
        ctx.platform = parsed.platform;
    }
    ctx
}

fn advance(
    plan: &AlarmPlan,
    ctx: &EvalContext,
    saved: Option<&AlarmState>,
    bundle: &PolicyBundle,
    foreground_package: &str,
    defer_ring: bool,
) -> (AlarmState, Option<AlarmClock>, Option<AlarmPlay>) {
    let task_open = require_unmet(plan, ctx, &bundle.extensions, &bundle.profiles);
    let met = condition_met(plan, ctx, &bundle.extensions, &bundle.profiles)
        || require_done(plan, task_open);
    let pause = companion_pause(plan, foreground_package, &bundle.extensions);
    let quiet = quiet_match(plan, foreground_package) || pause;
    let mut state = saved.cloned().unwrap_or(AlarmState {
        plan_id: plan.id.clone(),
        armed: true,
        last_fired_unix_ms: 0,
        disarmed: false,
    });
    if state.plan_id.is_empty() {
        state.plan_id.clone_from(&plan.id);
    }
    // Unset stays on. Explicit false keeps the runtime and schedules nothing.
    if !plan.enabled.unwrap_or(true) {
        return (state, None, None);
    }
    // An unlock-gated disarm outranks every re-arm path. A met stop, a require,
    // or a quiet hold must not resurrect it.
    if state.disarmed {
        return (state, None, None);
    }
    // Opening a companion app that gates this alarm pauses it. Clearing last_fired
    // makes it ring again as soon as that app is gone and the task is open.
    if pause {
        state.last_fired_unix_ms = 0;
    }
    // Quiet is not a stop. Clearing last_fired here would ring the moment
    // the app closes. A missing require fact is not a new episode either:
    // boot runs before a companion signal is published.
    if !state.armed
        && !met
        && !quiet
        && episode_may_restart(
            plan,
            ctx,
            &bundle.extensions,
            &bundle.profiles,
            state.last_fired_unix_ms,
        )
    {
        state.armed = true;
        state.last_fired_unix_ms = 0;
    }
    let decision = decide(
        plan,
        ctx.now_unix_ms,
        &state,
        met,
        ctx.utc_offset_minutes,
        false,
        quiet,
    );
    let ring_now = if !defer_ring && decision.outcome() == AlarmOutcome::Fire {
        Some(AlarmPlay {
            plan_id: plan.id.clone(),
            ring: decision.ring.clone(),
        })
    } else {
        None
    };
    let clock = clock_for(plan, ctx, &decision, &bundle.profiles);
    let stopped = decision.outcome() == AlarmOutcome::Stop;
    let mut state = decision.state.unwrap_or(state);
    // A require that stops before the first ring still has to know which
    // window it finished, or the next morning looks like the same episode.
    if stopped && state.last_fired_unix_ms == 0 && plan.active_window.is_some() {
        state.last_fired_unix_ms = ctx.now_unix_ms;
    }
    (state, clock, ring_now)
}

const EXTERNAL_COMPANION_CONFIG_TYPE: &str = "lockin.extension.v1.ExternalCompanionConfig";

/// Pauses an alarm while the user is inside an external companion app whose signals
/// gate `plan.require`.
fn companion_pause(plan: &AlarmPlan, foreground: &str, extensions: &[InstalledExtension]) -> bool {
    if foreground.is_empty() {
        return false;
    }
    let Some(require) = plan.require.as_ref() else {
        return false;
    };
    let mut matching_ext_ids = Vec::new();
    for ext in extensions {
        if !ext.enabled {
            continue;
        }
        let Some(manifest) = ext.manifest.as_ref() else {
            continue;
        };
        if manifest.config_type != EXTERNAL_COMPANION_CONFIG_TYPE {
            continue;
        }
        if let Ok(cfg) = ExternalCompanionConfig::decode(ext.config.as_slice())
            && cfg.provider_package == foreground
        {
            matching_ext_ids.push(manifest.id.as_str());
        }
    }
    !matching_ext_ids.is_empty() && gate_refs_any_extension(require, &matching_ext_ids)
}

fn gate_refs_any_extension(gate: &Gate, ext_ids: &[&str]) -> bool {
    match gate.kind.as_ref() {
        Some(gate::Kind::Signal(signal)) => ext_ids.contains(&signal.extension_id.as_str()),
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => list
            .gates
            .iter()
            .any(|child| gate_refs_any_extension(child, ext_ids)),
        _ => false,
    }
}

fn require_done(plan: &AlarmPlan, task_open: bool) -> bool {
    plan.require
        .as_ref()
        .is_some_and(|gate| gate.kind.is_some())
        && !task_open
}

fn clock_for(
    plan: &AlarmPlan,
    ctx: &EvalContext,
    decision: &lockin_proto::alarm::v1::AlarmDecision,
    profiles: &[lockin_proto::policy::v1::Profile],
) -> Option<AlarmClock> {
    let (at_unix_ms, audible) = if decision.outcome() == AlarmOutcome::Stop {
        let clear = next_stop_clear_unix_ms(plan, ctx, profiles);
        if clear > ctx.now_unix_ms {
            (clear, false)
        } else {
            (opening(plan, ctx), true)
        }
    } else if decision.next_fire_unix_ms > ctx.now_unix_ms {
        (decision.next_fire_unix_ms, true)
    } else if keep_window_clock(plan, decision) {
        (opening(plan, ctx), true)
    } else {
        return None;
    };
    if at_unix_ms <= ctx.now_unix_ms {
        return None;
    }
    Some(AlarmClock {
        plan_id: plan.id.clone(),
        at_unix_ms,
        audible,
    })
}

fn opening(plan: &AlarmPlan, ctx: &EvalContext) -> i64 {
    next_alarm_opening(plan, ctx.now_unix_ms, ctx.utc_offset_minutes)
}

/// A require stopped the plan inside this window. Keep tomorrow's opening
/// scheduled when the signal drops out, so that gap does not cancel the clock.
fn keep_window_clock(plan: &AlarmPlan, decision: &lockin_proto::alarm::v1::AlarmDecision) -> bool {
    let Some(state) = decision.state.as_ref() else {
        return false;
    };
    !state.armed
        && !state.disarmed
        && plan.active_window.is_some()
        && plan
            .require
            .as_ref()
            .is_some_and(|gate| gate.kind.is_some())
}

fn policy_wake(
    dir: &Path,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<Option<i64>, CoreError> {
    let runtime = match crate::policy_store::open_store(dir).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })? {
        Some(open) => open.runtime.unwrap_or_default(),
        None => RuntimeState::default(),
    };
    Ok(
        next_static_wake(bundle, &runtime, now_unix_ms, utc_offset_minutes)
            .into_iter()
            .chain(crate::night_contract::next_wake(
                dir,
                bundle,
                now_unix_ms,
                utc_offset_minutes,
            )?)
            .min(),
    )
}

fn read_plans(dir: &Path) -> Result<AlarmPlans, CoreError> {
    let bytes = match std::fs::read(dir.join(ALARMS_NAME)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AlarmPlans::default());
        }
        Err(err) => return Err(io_error(&err)),
    };
    if bytes.is_empty() {
        return Ok(AlarmPlans::default());
    }
    AlarmPlans::decode(bytes.as_slice()).map_err(|error| decode_error("AlarmPlans", &error))
}

fn read_runtime(dir: &Path) -> Result<AlarmRuntime, CoreError> {
    let bytes = match std::fs::read(dir.join(RUNTIME_NAME)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AlarmRuntime::default());
        }
        Err(err) => return Err(io_error(&err)),
    };
    if bytes.is_empty() {
        return Ok(AlarmRuntime::default());
    }
    // A torn write is rebuilt from the plans. It must not brick the scheduler.
    Ok(AlarmRuntime::decode(bytes.as_slice()).unwrap_or_default())
}

fn read_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = crate::flow_edit::read_bundle(dir).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

fn write_runtime(dir: &Path, runtime: &AlarmRuntime) -> Result<(), CoreError> {
    std::fs::create_dir_all(dir).map_err(|err| io_error(&err))?;
    std::fs::write(dir.join(RUNTIME_NAME), runtime.encode_to_vec()).map_err(|err| io_error(&err))
}

fn io_error(err: &std::io::Error) -> CoreError {
    CoreError::Store {
        reason: err.to_string(),
    }
}

#[cfg(test)]
#[path = "alarm_tests.rs"]
mod tests;
