//! One durable event step over `policy_store.pb`.
//!
//! `bundle_wire` is copied forward byte for byte. A transition that is not
//! applied is returned without a write.
//!
//! Live Block/Allow comes only from [`lockin_policy::evaluate`]. `transition`
//! still advances continuity, wake-ups, and runtime bookkeeping; its
//! `EffectIntent`s are replaced so they cannot diverge from evaluate.
//! Authoring previews keep [`lockin_policy::simulate`] → `transition`.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::sync::Mutex;

#[cfg(test)]
use std::cell::RefCell;

use lockin_policy::{CompileInput, Snapshot, compile_policy, evaluate, transition};
use lockin_proto::activity::v1::BlockRecord;
use lockin_proto::builtin::v1::{AppsConfig, PackageStrikePolicy};
use lockin_proto::commitment::v1::{EditOp, PendingKind, edit_op};
use lockin_proto::policy::v1::{
    Decision, EffectIntent, EvalContext, Event, FlowAttempts, LadderReset, Lockout, PackageStrike,
    ResponseLadder, Transition, TransitionStatus, Verdict, response_step,
};
use lockin_proto::sync::v1::{
    OutboxRecord, PolicyBundle, PolicyStore, RuntimeState, outbox_record::Body,
};
use prost::Message;

use crate::policy_store::{self, CommitError};
use crate::{CoreError, decode_error, flow_edit};

const STORE_NAME: &str = "policy_store.pb";
const MINUTE_MS: i64 = 60_000;

#[cfg(not(test))]
static RUNTIME_DIR: Mutex<Option<String>> = Mutex::new(None);

#[cfg(test)]
thread_local! {
    static TEST_RUNTIME_DIR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) fn note_runtime_dir(dir: &str) {
    if dir.is_empty() {
        return;
    }
    #[cfg(test)]
    {
        TEST_RUNTIME_DIR.with(|cell| *cell.borrow_mut() = Some(dir.to_owned()));
    }
    #[cfg(not(test))]
    {
        *RUNTIME_DIR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(dir.to_owned());
    }
}

pub(crate) fn noted_runtime_dir() -> Option<PathBuf> {
    #[cfg(test)]
    let found = TEST_RUNTIME_DIR.with(|cell| cell.borrow().clone().map(PathBuf::from));
    #[cfg(not(test))]
    let found = RUNTIME_DIR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(PathBuf::from);
    found
}

/// Reads the stored policy, applies one event, and commits an applied step.
///
/// `event.policy_revision` and `event.state_revision` are stamped from the
/// store when they are zero. A non-zero mismatch is rejected as stale.
/// Nothing is written unless the transition is applied and its runtime bytes
/// changed.
///
/// Enforcement effects are taken from [`evaluate`], not from `transition`'s
/// multi-flow walk.
///
/// # Errors
/// Returns [`CoreError::Decode`] when a message is not valid protobuf.
/// Returns [`CoreError::Store`] when the store cannot be read or committed.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_event(
    files_dir: String,
    context: Vec<u8>,
    event: Vec<u8>,
    foreground_package: String,
    continuity_proven: bool,
) -> Result<Vec<u8>, CoreError> {
    note_runtime_dir(&files_dir);
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let mut context = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    let mut event =
        Event::decode(event.as_slice()).map_err(|error| decode_error("Event", &error))?;
    let stored = read_store(dir)?;
    let bundle = match stored.as_ref() {
        Some(store) if !store.bundle_wire.is_empty() => {
            PolicyBundle::decode(store.bundle_wire.as_slice())
                .map_err(|error| decode_error("PolicyBundle", &error))?
        }
        _ => PolicyBundle::default(),
    };
    let bundle_wire = stored
        .as_ref()
        .map(|store| store.bundle_wire.clone())
        .unwrap_or_default();
    let prior = stored
        .as_ref()
        .and_then(|store| store.runtime.clone())
        .unwrap_or_default();
    if event.policy_revision == 0 {
        event.policy_revision = bundle.revision;
    }
    if event.state_revision == 0 {
        event.state_revision = prior.state_revision;
    }
    let compiled = compile_policy(&CompileInput::new(&bundle));
    let at = if context.trusted_unix_ms != 0 {
        context.trusted_unix_ms
    } else if event.at_unix_ms != 0 {
        event.at_unix_ms
    } else {
        context.now_unix_ms
    };
    context
        .grants
        .extend(crate::night_runtime::active_grants(&files_dir, at)?);
    // evaluate reads attempts/lockouts/strikes from context; mirror the prior runtime.
    context.attempts.clone_from(&prior.attempts);
    context.lockouts.clone_from(&prior.lockouts);
    context.reflects.clone_from(&prior.reflects);
    context.pauses.clone_from(&prior.pauses);
    context.strikes.clone_from(&prior.strikes);
    let mut snapshot = Snapshot::new(
        at,
        context.utc_offset_minutes,
        &foreground_package,
        &context.device_id,
        continuity_proven,
        &event,
    );
    snapshot.usage = &context.usage;
    snapshot.grants = &context.grants;
    snapshot.signals = &context.signals;
    snapshot.session_minutes = context.session_minutes;
    snapshot.day_starts_minute = context.day_starts_minute;
    let step = transition(&bundle, &compiled, &snapshot, &prior);
    let verdict = evaluate(&bundle, &context, &event);
    let step = align_live_effects(step, &prior, &verdict, &event, at);
    if step.status() == TransitionStatus::Applied && step.runtime_wire != prior.encode_to_vec() {
        let runtime = RuntimeState::decode(step.runtime_wire.as_slice())
            .map_err(|error| decode_error("RuntimeState", &error))?;
        let next = PolicyStore {
            bundle_wire,
            runtime: Some(runtime),
        };
        policy_store::commit(
            dir,
            bundle.revision,
            prior.state_revision,
            &next.encode_to_vec(),
        )
        .map_err(store_error)?;
    }
    Ok(step.encode_to_vec())
}

/// Continuity / stale / duplicate gates are not enforcement decisions.
fn enforcement_gated(step: &Transition) -> bool {
    matches!(
        step.status(),
        TransitionStatus::RejectedStale | TransitionStatus::RejectedTime
    ) || step.trace.iter().any(|item| {
        matches!(
            item.code.as_str(),
            "continuity"
                | "stale"
                | "scheduled_revision"
                | "duplicate"
                | "state_revision_exhausted"
                | "outbox_sequence_exhausted"
        )
    })
}

fn effects_from_verdict(verdict: &Verdict, at: i64) -> Vec<EffectIntent> {
    if verdict.decision() == Decision::Allow {
        return Vec::new();
    }
    let Some(step) = &verdict.step else {
        return Vec::new();
    };
    vec![EffectIntent {
        id: format!("{}:{}", verdict.flow_id, step.node_id),
        flow_id: verdict.flow_id.clone(),
        node_id: step.node_id.clone(),
        at_unix_ms: at,
        step: Some(step.clone()),
    }]
}

fn align_live_effects(
    mut step: Transition,
    prior: &RuntimeState,
    verdict: &Verdict,
    event: &Event,
    at: i64,
) -> Transition {
    if enforcement_gated(&step) {
        step.effects.clear();
        return step;
    }
    let effects = effects_from_verdict(verdict, at);
    if step.effects == effects {
        return step;
    }
    let applied = step.status() == TransitionStatus::Applied;
    let mut runtime = if applied {
        RuntimeState::decode(step.runtime_wire.as_slice()).unwrap_or_else(|_| prior.clone())
    } else {
        prior.clone()
    };
    // Drop EffectIntents this step just appended (they are the trailing records).
    if applied {
        let mut left = step.effects.len();
        while left > 0 {
            match runtime.outbox.last() {
                Some(record) if matches!(record.body, Some(Body::EffectIntent(_))) => {
                    runtime.outbox.pop();
                    left -= 1;
                }
                _ => break,
            }
        }
    } else if !event.event_id.is_empty() {
        keep_event_window(&mut runtime);
        if !runtime
            .applied_event_ids
            .iter()
            .any(|id| id == &event.event_id)
        {
            runtime.applied_event_ids.push(event.event_id.clone());
        }
        append_outbox(&mut runtime, Body::Event(event.encode_to_vec()), at);
        let Some(revision) = runtime.state_revision.checked_add(1) else {
            step.effects.clear();
            return step;
        };
        runtime.state_revision = revision;
    }
    if !effects.is_empty() {
        if !verdict.flow_id.is_empty() {
            let count = runtime
                .attempts
                .iter()
                .find(|row| row.flow_id == verdict.flow_id)
                .map_or(1, |row| row.count.max(1));
            write_attempt(&mut runtime, &verdict.flow_id, count, at);
            if !verdict.triggered_lockouts.is_empty() {
                for l in &verdict.triggered_lockouts {
                    if l.until_unix_ms > at {
                        write_lockout(&mut runtime, &l.flow_id, &l.branch_id, l.until_unix_ms);
                    }
                }
            } else if verdict.lockout_until_unix_ms > at {
                write_lockout(
                    &mut runtime,
                    &verdict.flow_id,
                    &verdict.branch_id,
                    verdict.lockout_until_unix_ms,
                );
            }
        }
        for effect in &effects {
            append_outbox(&mut runtime, Body::EffectIntent(effect.encode_to_vec()), at);
        }
        if !applied && runtime.state_revision == prior.state_revision {
            let Some(revision) = runtime.state_revision.checked_add(1) else {
                step.effects.clear();
                return step;
            };
            runtime.state_revision = revision;
        }
    }
    step.effects = effects;
    step.status = TransitionStatus::Applied.into();
    step.runtime_wire = runtime.encode_to_vec();
    step
}

fn keep_event_window(runtime: &mut RuntimeState) {
    const EVENT_WINDOW: usize = 256;
    if runtime.applied_event_ids.len() < EVENT_WINDOW {
        return;
    }
    let drop_count = runtime
        .applied_event_ids
        .len()
        .saturating_add(1)
        .saturating_sub(EVENT_WINDOW);
    runtime.applied_event_ids.drain(..drop_count);
}

fn append_outbox(runtime: &mut RuntimeState, body: Body, now: i64) {
    runtime.outbox_sequence = runtime.outbox_sequence.saturating_add(1);
    runtime.outbox.push(OutboxRecord {
        id: format!("o-{:020}", runtime.outbox_sequence),
        at_unix_ms: now,
        body: Some(body),
        ..OutboxRecord::default()
    });
    let drop_count = runtime.outbox.len().saturating_sub(1000);
    runtime.outbox.drain(..drop_count);
    runtime.outbox_overflow_count = runtime
        .outbox_overflow_count
        .saturating_add(u64::try_from(drop_count).unwrap_or(u64::MAX));
}

fn write_attempt(runtime: &mut RuntimeState, flow_id: &str, count: i32, now: i64) {
    if let Some(row) = runtime
        .attempts
        .iter_mut()
        .find(|row| row.flow_id == flow_id)
    {
        row.count = count;
        return;
    }
    runtime.attempts.push(FlowAttempts {
        flow_id: flow_id.to_owned(),
        count,
        window_started_unix_ms: now,
    });
}

fn write_lockout(runtime: &mut RuntimeState, flow_id: &str, branch_id: &str, until: i64) {
    if let Some(row) = runtime
        .lockouts
        .iter_mut()
        .find(|row| row.flow_id == flow_id && row.branch_id == branch_id)
    {
        if row.until_unix_ms < until {
            row.until_unix_ms = until;
        }
        return;
    }
    runtime.lockouts.push(Lockout {
        flow_id: flow_id.to_owned(),
        until_unix_ms: until,
        branch_id: branch_id.to_owned(),
    });
}

/// Evaluates background signal-driven rules (e.g. Driving, Downloads, Lychnikon)
/// and returns an encoded [`RuntimeState`] containing any newly triggered lockouts.
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn evaluate_signal_lockouts(bundle: Vec<u8>, context: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let ctx = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    let lockouts = lockin_policy::evaluate_signal_lockouts(&bundle, &ctx);
    Ok(RuntimeState {
        lockouts,
        ..RuntimeState::default()
    }
    .encode_to_vec())
}

/// Writes pauses, reflects, and lockouts into the local policy store.
///
/// Other runtime fields stay as they are. A missing store is left missing, so this
/// cannot create an empty bundle. An unchanged triple is not written.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `holds` is not a [`RuntimeState`].
/// Returns [`CoreError::Store`] when the file cannot be locked or replaced.
#[allow(clippy::needless_pass_by_value)]
pub fn store_window_holds(files_dir: String, holds: Vec<u8>) -> Result<(), CoreError> {
    let patch = RuntimeState::decode(holds.as_slice())
        .map_err(|error| decode_error("RuntimeState", &error))?;
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let Some(stored) = read_store(dir)? else {
        return Ok(());
    };
    let mut runtime = stored.runtime.clone().unwrap_or_default();
    if runtime.pauses == patch.pauses
        && runtime.reflects == patch.reflects
        && runtime.lockouts == patch.lockouts
    {
        return Ok(());
    }
    runtime.pauses = patch.pauses;
    runtime.reflects = patch.reflects;
    runtime.lockouts = patch.lockouts;
    commit_runtime(dir, stored, runtime)
}

/// Encoded [`RuntimeState`] from `policy_store.pb`.
///
/// A missing store is an empty runtime.
///
/// # Errors
/// Returns [`CoreError::Decode`] when the file is not a store.
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_runtime(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let runtime = read_store(Path::new(&files_dir))?
        .and_then(|store| store.runtime)
        .unwrap_or_default();
    Ok(runtime.encode_to_vec())
}

/// Reads outbox records since the given `since_id` (exclusive), up to `limit` records.
///
/// Records are returned in insertion order (oldest first) as encoded `OutboxRecord` bytes.
/// A sequence cursor continues after acknowledgement or eviction. An absent legacy
/// cursor restarts at the oldest pending record, possibly returning duplicates.
/// Empty `since_id` starts at the oldest pending record.
///
/// # Errors
/// Returns [`CoreError::Decode`] when the file is not a store.
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_outbox(
    files_dir: String,
    since_id: String,
    limit: u32,
) -> Result<Vec<Vec<u8>>, CoreError> {
    let runtime = read_store(Path::new(&files_dir))?
        .and_then(|store| store.runtime)
        .unwrap_or_default();

    let start_index = if since_id.is_empty() {
        0
    } else if let Some(sequence) = outbox_sequence(&since_id) {
        if sequence == 0 || sequence > runtime.outbox_sequence {
            return Err(CoreError::Store {
                reason: "invalid outbox cursor".into(),
            });
        }
        runtime
            .outbox
            .iter()
            .position(|record| outbox_sequence(&record.id).is_some_and(|number| number > sequence))
            .unwrap_or(runtime.outbox.len())
    } else {
        runtime
            .outbox
            .iter()
            .position(|record| record.id == since_id)
            .map_or(0, |pos| pos + 1)
    };

    let end_index = start_index
        .saturating_add(limit as usize)
        .min(runtime.outbox.len());
    Ok(runtime.outbox[start_index..end_index]
        .iter()
        .map(OutboxRecord::encode_to_vec)
        .collect())
}

/// Enqueues a sanitized actual block only when its verdict opts in to buddy sharing.
/// Returns an empty ID for a non-block or non-visible verdict.
/// The caller must provide the block made from that verdict, not a speculative event.
/// The returned block uses the durable outbox ID instead of the local block ID.
///
/// # Errors
/// Returns [`CoreError`] for malformed or inconsistent input, exhausted counters, or store failure.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn enqueue_buddy_block(
    files_dir: String,
    verdict: Vec<u8>,
    block: Vec<u8>,
) -> Result<String, CoreError> {
    let verdict =
        Verdict::decode(verdict.as_slice()).map_err(|error| decode_error("Verdict", &error))?;
    if verdict.decision() != Decision::Block || !verdict.notify_buddy {
        return Ok(String::new());
    }
    let block = BlockRecord::decode(block.as_slice())
        .map_err(|error| decode_error("BlockRecord", &error))?;
    if block.id.is_empty()
        || block.app_id.is_empty()
        || block.flow_id.is_empty()
        || block.flow_id != verdict.flow_id
        || block.decision() != Decision::Block
    {
        return Err(CoreError::Store {
            reason: "inconsistent buddy block".into(),
        });
    }
    note_runtime_dir(&files_dir);
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let store = read_store(dir)?.unwrap_or_default();
    let mut runtime = store.runtime.clone().unwrap_or_default();
    let app_id = block.app_id;
    let flow_id = block.flow_id;
    let flow_title = if !block.flow_title.trim().is_empty() {
        block.flow_title.trim().to_owned()
    } else if !store.bundle_wire.is_empty() {
        PolicyBundle::decode(store.bundle_wire.as_slice())
            .ok()
            .and_then(|bundle| {
                bundle
                    .flows
                    .iter()
                    .find(|f| f.id == flow_id && !f.title.trim().is_empty())
                    .map(|f| f.title.trim().to_owned())
                    .or_else(|| {
                        bundle
                            .night_plans
                            .iter()
                            .any(|n| n.id == flow_id)
                            .then(|| "Night".to_owned())
                    })
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    let source = block.source;
    let at_unix_ms = block.at_unix_ms;
    let step_index = verdict.step_index;
    let id = append_buddy_outbox_record(&mut runtime, at_unix_ms, |id| {
        let sanitized = BlockRecord {
            id: id.to_owned(),
            at_unix_ms,
            flow_id,
            flow_title,
            step_index,
            decision: Decision::Block.into(),
            app_id,
            source,
            ..BlockRecord::default()
        };
        Body::BuddyBlock(sanitized.encode_to_vec())
    })?;
    commit_runtime(dir, store, runtime)?;
    Ok(id)
}

/// Returns only buddy block records not yet dispatched to this partnership.
/// It does not snapshot recipients; the caller must check the partnership's
/// eligibility, including whether it may see older blocks, before sending.
///
/// # Errors
/// Returns [`CoreError`] for an empty partnership ID or store failure.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_buddy_outbox(
    files_dir: String,
    partnership_id: String,
    limit: u32,
) -> Result<Vec<Vec<u8>>, CoreError> {
    if partnership_id.is_empty() {
        return Err(CoreError::Store {
            reason: "empty partnership id".into(),
        });
    }
    let runtime = read_store(Path::new(&files_dir))?
        .and_then(|store| store.runtime)
        .unwrap_or_default();
    Ok(runtime
        .outbox
        .iter()
        .filter(|record| {
            matches!(
                record.body,
                Some(Body::BuddyBlock(_) | Body::BuddyBrowsing(_))
            ) && !record.dispatched_partnership_ids.contains(&partnership_id)
        })
        .take(limit as usize)
        .map(OutboxRecord::encode_to_vec)
        .collect())
}

/// Marks relay acceptance for one record and partnership, not buddy delivery.
/// Returns false if the record is missing or is not a buddy block.
///
/// # Errors
/// Returns [`CoreError`] for an empty partnership ID, exhausted revision, or store failure.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn mark_buddy_outbox_dispatched(
    files_dir: String,
    id: String,
    partnership_id: String,
) -> Result<bool, CoreError> {
    if partnership_id.is_empty() {
        return Err(CoreError::Store {
            reason: "empty partnership id".into(),
        });
    }
    note_runtime_dir(&files_dir);
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let store = read_store(dir)?.unwrap_or_default();
    let mut runtime = store.runtime.clone().unwrap_or_default();
    let Some(record) = runtime.outbox.iter_mut().find(|record| {
        record.id == id
            && matches!(
                record.body,
                Some(Body::BuddyBlock(_) | Body::BuddyBrowsing(_))
            )
    }) else {
        return Ok(false);
    };
    if record.dispatched_partnership_ids.contains(&partnership_id) {
        return Ok(true);
    }
    record.dispatched_partnership_ids.push(partnership_id);
    commit_runtime(dir, store, runtime)?;
    Ok(true)
}

pub(crate) fn append_buddy_outbox_record(
    runtime: &mut RuntimeState,
    at_unix_ms: i64,
    build_body: impl FnOnce(&str) -> Body,
) -> Result<String, CoreError> {
    let sequence = runtime
        .outbox_sequence
        .checked_add(1)
        .ok_or_else(|| CoreError::Store {
            reason: "outbox sequence exhausted".into(),
        })?;
    let id = format!("o-{sequence:020}");
    let body = build_body(&id);
    runtime.outbox_sequence = sequence;
    runtime.outbox.push(OutboxRecord {
        id: id.clone(),
        at_unix_ms,
        body: Some(body),
        ..OutboxRecord::default()
    });
    let dropped = runtime.outbox.len().saturating_sub(1000);
    runtime.outbox.drain(..dropped);
    runtime.outbox_overflow_count = runtime
        .outbox_overflow_count
        .saturating_add(u64::try_from(dropped).unwrap_or(u64::MAX));
    Ok(id)
}

/// Saves [`PackageStrikePolicy`] onto `bundle.apps.strike_policy` and records it in
/// `policy_flow_edits.pb`.
///
/// While protection is active, edits that loosen an enabled strike policy (`max_strikes` up,
/// `suspend_minutes` down, or disabling `enabled` / `count_*` / `os_suspend`) queue an edit
/// challenge instead of writing immediately.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `policy_bytes` is not a `PackageStrikePolicy`.
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when a loosening change waits.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn save_strike_policy(
    files_dir: String,
    policy_bytes: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    note_runtime_dir(&files_dir);
    let proposed = PackageStrikePolicy::decode(policy_bytes.as_slice())
        .map_err(|error| decode_error("PackageStrikePolicy", &error))?;
    let dir = Path::new(&files_dir);
    let bundle = crate::hold::read_bundle(dir)?;
    if crate::flows::protection_active(bundle.commitment.as_ref())
        && let Some(current) = bundle
            .apps
            .as_ref()
            .and_then(|apps| apps.strike_policy.as_ref())
        && loosens_strike_policy(current, &proposed)
    {
        let draft = lockin_policy::PendingDraft {
            sentence: "Ease package strike suspension policy.".to_owned(),
            kind: PendingKind::Loosen,
            op: EditOp {
                entity: "apps".to_owned(),
                entity_id: "strike_policy".to_owned(),
                field_path: "strike_policy".to_owned(),
                body: Some(edit_op::Body::Replace(proposed.encode_to_vec())),
            },
        };
        let edit = crate::edit::queue_one(dir, draft, now_unix_ms)?;
        return Err(crate::edit::edit_challenge(&edit));
    }
    store_strike_policy_now(dir, proposed)
}

pub(crate) fn apply_strike_policy_op(dir: &Path, op: &EditOp) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::Replace(bytes)) = op.body.as_ref() else {
        return flow_edit::read_bundle(dir).map_err(|err| CoreError::Store {
            reason: err.to_string(),
        });
    };
    let policy = PackageStrikePolicy::decode(bytes.as_slice())
        .map_err(|error| decode_error("PackageStrikePolicy", &error))?;
    store_strike_policy_now(dir, policy)
}

fn loosens_strike_policy(current: &PackageStrikePolicy, proposed: &PackageStrikePolicy) -> bool {
    if !current.enabled {
        return false;
    }
    if !proposed.enabled {
        return true;
    }
    let max_strikes_up = proposed.max_strikes.max(1) > current.max_strikes.max(1);
    let suspend_down = (current.suspend_minutes <= 0 && proposed.suspend_minutes > 0)
        || (current.suspend_minutes > 0 && proposed.suspend_minutes < current.suspend_minutes);
    let disables_counts = (current.count_screen_blocks && !proposed.count_screen_blocks)
        || (current.count_keyword_blocks && !proposed.count_keyword_blocks)
        || (current.count_rule_blocks && !proposed.count_rule_blocks);
    let disables_os_suspend = current.os_suspend && !proposed.os_suspend;
    let window_shorter = current.window_minutes > 0
        && proposed.window_minutes > 0
        && proposed.window_minutes < current.window_minutes;
    max_strikes_up || suspend_down || disables_counts || disables_os_suspend || window_shorter
}

fn store_strike_policy_now(dir: &Path, policy: PackageStrikePolicy) -> Result<Vec<u8>, CoreError> {
    let mut bundle = crate::hold::read_bundle(dir)?;
    let apps = bundle.apps.get_or_insert_with(AppsConfig::default);
    apps.strike_policy = Some(policy);
    bundle.revision = bundle.revision.saturating_add(1);
    let encoded = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    crate::bundle_edit::record(dir, |edits| {
        let apps = edits.apps.get_or_insert_with(AppsConfig::default);
        apps.strike_policy = Some(policy);
    })?;
    Ok(encoded)
}

/// Records one block strike for `app_id`, updates `runtime.attempts` for `flow_id`, and
/// triggers suspension when the global strike policy threshold is reached or the matching
/// flow's block step sets `suspend_package`.
///
/// A suspend with no `lockout_minutes` and no `lockout_rest_of_day` lasts only while that
/// rule still matches. An explicit lockout, or the strike-policy duration, is what keeps
/// the package suspended after the condition stops.
///
/// Returns the encoded [`PackageStrike`] for `app_id`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when `app_id` is empty or the store
/// cannot be read or committed.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn record_package_strike(
    files_dir: String,
    app_id: String,
    flow_id: String,
    source_kind: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<Vec<u8>, CoreError> {
    note_runtime_dir(&files_dir);
    let app_id = app_id.trim();
    if app_id.is_empty() {
        return Err(CoreError::Store {
            reason: "empty app id".to_owned(),
        });
    }
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let store = read_store(dir)?.unwrap_or_default();
    let bundle = if store.bundle_wire.is_empty() {
        PolicyBundle::default()
    } else {
        PolicyBundle::decode(store.bundle_wire.as_slice())
            .map_err(|error| decode_error("PolicyBundle", &error))?
    };
    let mut runtime = store.runtime.clone().unwrap_or_default();
    let day_starts_minute = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);

    let flow_opt = if flow_id.is_empty() {
        None
    } else {
        bundle.flows.iter().find(|flow| flow.id == flow_id)
    };
    let attempt_count = if flow_id.is_empty() {
        1
    } else {
        increment_flow_attempt(
            &mut runtime,
            &flow_id,
            flow_opt.and_then(|flow| flow.respond.as_ref()),
            now_unix_ms,
            utc_offset_minutes,
            day_starts_minute,
        )
    };

    let strike_policy = bundle
        .apps
        .as_ref()
        .and_then(|apps| apps.strike_policy.as_ref());
    let strike_index = if let Some(index) = runtime
        .strikes
        .iter()
        .position(|strike| strike.app_id == app_id)
    {
        index
    } else {
        runtime.strikes.push(PackageStrike {
            app_id: app_id.to_owned(),
            window_started_unix_ms: now_unix_ms,
            ..PackageStrike::default()
        });
        runtime.strikes.len() - 1
    };

    let strike = &mut runtime.strikes[strike_index];
    // A zero deadline is a condition-scoped suspend, not an expired lockout.
    if strike.suspended_until_unix_ms > 0 && strike.suspended_until_unix_ms <= now_unix_ms {
        strike.os_suspend = false;
        strike.suspended_until_unix_ms = 0;
    }
    let window_minutes = strike_policy.map_or(0, |policy| policy.window_minutes);
    let window_expired = strike.window_started_unix_ms == 0
        || if window_minutes > 0 {
            now_unix_ms.saturating_sub(strike.window_started_unix_ms)
                > i64::from(window_minutes).saturating_mul(MINUTE_MS)
        } else {
            lockin_policy::local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute)
                != lockin_policy::local_day_at(
                    strike.window_started_unix_ms,
                    utc_offset_minutes,
                    day_starts_minute,
                )
        };
    if window_expired {
        strike.screen_blocks = 0;
        strike.keyword_blocks = 0;
        strike.rule_blocks = 0;
        strike.window_started_unix_ms = now_unix_ms;
    }

    match source_kind.as_str() {
        "screen" => strike.screen_blocks = strike.screen_blocks.saturating_add(1),
        "keyword" => strike.keyword_blocks = strike.keyword_blocks.saturating_add(1),
        "rule" => strike.rule_blocks = strike.rule_blocks.saturating_add(1),
        _ => {}
    }

    if let Some(policy) = strike_policy
        && policy.enabled
    {
        let counted = (if policy.count_screen_blocks {
            strike.screen_blocks
        } else {
            0
        })
        .saturating_add(if policy.count_keyword_blocks {
            strike.keyword_blocks
        } else {
            0
        })
        .saturating_add(if policy.count_rule_blocks {
            strike.rule_blocks
        } else {
            0
        });
        if counted >= policy.max_strikes.max(1) {
            let until = if policy.suspend_minutes > 0 {
                now_unix_ms
                    .saturating_add(i64::from(policy.suspend_minutes).saturating_mul(MINUTE_MS))
            } else {
                lockin_policy::next_day_start_unix_ms(
                    now_unix_ms,
                    utc_offset_minutes,
                    day_starts_minute,
                )
            };
            if until > strike.suspended_until_unix_ms {
                strike.suspended_until_unix_ms = until;
            }
            strike.os_suspend |= policy.os_suspend;
        }
    }

    if let Some(flow) = flow_opt
        && let Some(ladder) = flow.respond.as_ref()
        && let Some(step) = ladder
            .steps
            .iter()
            .rev()
            .find(|step| step.from_attempt <= attempt_count)
        && let Some(response_step::Action::Block(block)) = step.action.as_ref()
        && block.suspend_package
    {
        // `lockout_minutes` of 0 means no extra hold. Rest-of-day is its own flag.
        let mut until = 0i64;
        if block.lockout_minutes > 0 {
            until = now_unix_ms
                .saturating_add(i64::from(block.lockout_minutes).saturating_mul(MINUTE_MS));
        }
        if block.lockout_rest_of_day {
            until = until.max(lockin_policy::next_day_start_unix_ms(
                now_unix_ms,
                utc_offset_minutes,
                day_starts_minute,
            ));
        }
        if until > strike.suspended_until_unix_ms {
            strike.suspended_until_unix_ms = until;
        }
        strike.os_suspend = true;
    }

    let result_bytes = strike.encode_to_vec();
    commit_runtime(dir, store, runtime)?;
    Ok(result_bytes)
}

/// Returns encoded [`PackageStrike`] entries that should stay OS-suspended at `now_unix_ms`.
///
/// An explicit lockout (`suspended_until_unix_ms` still ahead) stays until that instant.
/// A suspend with no deadline stays only while a current rule still asks to suspend that
/// package. `context` is an [`EvalContext`]: its signals and UTC offset are used for that
/// re-check. An empty or unreadable context re-checks with no signals.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] or [`CoreError::Store`] when `policy_store.pb` cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn active_package_suspensions(
    files_dir: String,
    now_unix_ms: i64,
    context: Vec<u8>,
) -> Result<Vec<Vec<u8>>, CoreError> {
    note_runtime_dir(&files_dir);
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let store = read_store(dir)?.unwrap_or_default();
    let bundle = if store.bundle_wire.is_empty() {
        PolicyBundle::default()
    } else {
        PolicyBundle::decode(store.bundle_wire.as_slice())
            .map_err(|error| decode_error("PolicyBundle", &error))?
    };
    let mut runtime = store.runtime.clone().unwrap_or_default();
    let mut ctx = EvalContext::decode(context.as_slice()).unwrap_or_default();
    ctx.now_unix_ms = now_unix_ms;
    if ctx.day_starts_minute == 0 {
        ctx.day_starts_minute = bundle
            .settings
            .as_ref()
            .map_or(0, |settings| settings.day_starts_minute);
    }
    let at = if ctx.trusted_unix_ms != 0 {
        ctx.trusted_unix_ms
    } else {
        now_unix_ms
    };
    ctx.grants
        .extend(crate::night_runtime::active_grants(&files_dir, at)?);
    // Match apply_event so escalated ladders and night grants evaluate accurately.
    ctx.attempts.clone_from(&runtime.attempts);
    ctx.lockouts.clone_from(&runtime.lockouts);
    ctx.reflects.clone_from(&runtime.reflects);
    ctx.pauses.clone_from(&runtime.pauses);
    ctx.strikes.clone_from(&runtime.strikes);
    let mut changed = false;
    let mut active = Vec::new();
    for strike in &mut runtime.strikes {
        if !strike.os_suspend || strike.app_id.is_empty() {
            continue;
        }
        if strike.suspended_until_unix_ms > now_unix_ms {
            active.push(strike.encode_to_vec());
            continue;
        }
        let verdict = evaluate(&bundle, &ctx, &foreground_app_event(&strike.app_id));
        if verdict_suspends(&verdict) {
            active.push(strike.encode_to_vec());
        } else {
            strike.os_suspend = false;
            strike.suspended_until_unix_ms = 0;
            changed = true;
        }
    }
    if changed {
        commit_runtime(dir, store, runtime)?;
    }
    Ok(active)
}

fn foreground_app_event(app_id: &str) -> Event {
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{HitSource, SelectorHit, event};

    Event {
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: app_id.to_owned(),
            source: HitSource::Foreground.into(),
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app_id.to_owned(),
                ..SelectorRef::default()
            }],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

fn verdict_suspends(verdict: &Verdict) -> bool {
    let suspends = |step: &lockin_proto::policy::v1::ResponseStep| {
        matches!(
            step.action.as_ref(),
            Some(response_step::Action::Block(block)) if block.suspend_package
        )
    };
    verdict.step.as_ref().is_some_and(suspends) || verdict.secondary_steps.iter().any(suspends)
}

fn increment_flow_attempt(
    runtime: &mut RuntimeState,
    flow_id: &str,
    ladder: Option<&ResponseLadder>,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    day_starts_minute: i32,
) -> i32 {
    if let Some(previous) = runtime
        .attempts
        .iter_mut()
        .find(|row| row.flow_id == flow_id)
    {
        let expired = match ladder.map_or(LadderReset::Day, ResponseLadder::reset) {
            LadderReset::Never => false,
            LadderReset::Rolling => {
                let minutes = i64::from(ladder.map_or(0, |l| l.reset_minutes));
                now_unix_ms.saturating_sub(previous.window_started_unix_ms) > minutes * MINUTE_MS
            }
            LadderReset::Unspecified | LadderReset::Day => {
                lockin_policy::local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute)
                    != lockin_policy::local_day_at(
                        previous.window_started_unix_ms,
                        utc_offset_minutes,
                        day_starts_minute,
                    )
            }
        };
        if expired {
            previous.count = 1;
            previous.window_started_unix_ms = now_unix_ms;
        } else {
            previous.count = previous.count.saturating_add(1);
        }
        return previous.count;
    }
    runtime.attempts.push(FlowAttempts {
        flow_id: flow_id.to_owned(),
        count: 1,
        window_started_unix_ms: now_unix_ms,
    });
    1
}

pub(crate) fn commit_runtime(
    dir: &Path,
    store: PolicyStore,
    mut runtime: RuntimeState,
) -> Result<(), CoreError> {
    let prior_revision = runtime.state_revision;
    runtime.state_revision = prior_revision
        .checked_add(1)
        .ok_or_else(|| CoreError::Store {
            reason: "state revision exhausted".into(),
        })?;
    let bundle_revision = if store.bundle_wire.is_empty() {
        0
    } else {
        PolicyBundle::decode(store.bundle_wire.as_slice())
            .map_err(|error| decode_error("PolicyBundle", &error))?
            .revision
    };
    let next = PolicyStore {
        bundle_wire: store.bundle_wire,
        runtime: Some(runtime),
    };
    policy_store::commit(dir, bundle_revision, prior_revision, &next.encode_to_vec())
        .map_err(store_error)
}

/// Acknowledges outbox records by their IDs, removing them from the store.
///
/// Only records that exist and are contiguous from the start of the outbox are removed.
/// A buddy block must not be removed until every intended partnership is settled;
/// this global operation does not determine the eligible recipient set.
/// Returns the number of records actually removed.
///
/// # Errors
/// Returns [`CoreError::Decode`] when the file is not a store.
/// Returns [`CoreError::Store`] when the file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn acknowledge_outbox(files_dir: String, event_ids: Vec<String>) -> Result<u32, CoreError> {
    note_runtime_dir(&files_dir);
    let dir = Path::new(&files_dir);
    let _guard = lock_runtime(dir)?;
    let stored = read_store(dir)?.unwrap_or_default();
    let mut runtime = stored.runtime.clone().unwrap_or_default();

    // Only acknowledge contiguous records from the start
    let mut acknowledged = 0u32;
    for id in &event_ids {
        if acknowledged as usize >= runtime.outbox.len() {
            break;
        }
        if runtime.outbox[acknowledged as usize].id == *id {
            acknowledged += 1;
        } else {
            break;
        }
    }

    if acknowledged > 0 {
        runtime.outbox.drain(0..acknowledged as usize);
        commit_runtime(dir, stored, runtime)?;
    }

    Ok(acknowledged)
}

// shortcut: only runtime writers take this lock; move locking into policy_store for all writers.
pub(crate) fn lock_runtime(dir: &Path) -> Result<File, CoreError> {
    fs::create_dir_all(dir).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    let lock = File::open(dir).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    lock.lock().map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    Ok(lock)
}

fn outbox_sequence(id: &str) -> Option<u64> {
    let digits = id.strip_prefix("o-")?;
    if digits.len() != 20 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn read_store(dir: &Path) -> Result<Option<PolicyStore>, CoreError> {
    if !dir.join(STORE_NAME).exists() {
        return Ok(None);
    }
    let bytes = policy_store::read_store(dir).map_err(store_error)?;
    PolicyStore::decode(bytes.as_slice())
        .map(Some)
        .map_err(|error| decode_error("PolicyStore", &error))
}

fn store_error(error: CommitError) -> CoreError {
    match error {
        CommitError::Corrupt => CoreError::Store {
            reason: "corrupt".to_owned(),
        },
        CommitError::Stale => CoreError::Store {
            reason: "stale".to_owned(),
        },
        CommitError::Io(reason) => CoreError::Store { reason },
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

#[cfg(test)]
mod strike_tests {
    use super::*;
    use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};
    use lockin_proto::common::v1::WeeklyWindow;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Flow, Gate, HitSource, ResponseLadder, ResponseStep, ScheduleGate,
        SelectorHit, event, gate,
    };

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "lockin-strikes-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn strike_policy_challenges_on_loosen_and_triggers_suspension() {
        let path = dir("threshold");
        let dir_path = Path::new(&path);
        let policy = PackageStrikePolicy {
            enabled: true,
            max_strikes: 2,
            window_minutes: 60,
            suspend_minutes: 30,
            count_screen_blocks: true,
            count_keyword_blocks: true,
            count_rule_blocks: false,
            os_suspend: true,
        };
        let bundle = PolicyBundle {
            revision: 1,
            commitment: Some(Commitment {
                active_level_id: "device-lock".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device-lock".to_owned(),
                    rank: 1,
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            apps: Some(AppsConfig {
                strike_policy: Some(policy),
                ..AppsConfig::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        // Loosening max_strikes up triggers EDIT_CHALLENGE.
        let mut looser = policy;
        looser.max_strikes = 4;
        let err = save_strike_policy(path.clone(), looser.encode_to_vec(), 1_000).unwrap_err();
        assert!(err.to_string().contains("EDIT_CHALLENGE"));

        // Recording a rule block does not count when count_rule_blocks is false.
        let s0 = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.app".to_owned(),
                String::new(),
                "rule".to_owned(),
                10_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(s0.rule_blocks, 1);
        assert_eq!(s0.suspended_until_unix_ms, 0);

        // Two screen/keyword blocks hit threshold 2.
        let s1 = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.app".to_owned(),
                String::new(),
                "screen".to_owned(),
                20_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(s1.screen_blocks, 1);
        assert_eq!(s1.suspended_until_unix_ms, 0);

        let s2 = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.app".to_owned(),
                String::new(),
                "keyword".to_owned(),
                30_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(s2.keyword_blocks, 1);
        assert_eq!(s2.suspended_until_unix_ms, 30_000 + 30 * MINUTE_MS);
        assert!(s2.os_suspend);

        let active = active_package_suspensions(path.clone(), 40_000, Vec::new()).unwrap();
        assert_eq!(active.len(), 1);

        // The deadline read clears the stored suspension, so the block is checked first.
        let ev = Event {
            at_unix_ms: 40_000,
            event_id: "fg-1".to_owned(),
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: "com.example.app".to_owned(),
                source: HitSource::Foreground.into(),
                selectors: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: "com.example.app".to_owned(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let step_bytes = apply_event(
            path.clone(),
            EvalContext {
                now_unix_ms: 40_000,
                trusted_unix_ms: 40_000,
                ..EvalContext::default()
            }
            .encode_to_vec(),
            ev.encode_to_vec(),
            "com.example.app".to_owned(),
            true,
        )
        .unwrap();
        let step = Transition::decode(step_bytes.as_slice()).unwrap();
        assert_eq!(step.effects.len(), 1);
        assert_eq!(step.effects[0].flow_id, "package-strike-suspension");
        assert!(
            active_package_suspensions(path.clone(), 30_000 + 30 * MINUTE_MS, Vec::new())
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn flow_suspend_package_and_window_reset_work() {
        let path = dir("flow-suspend");
        let dir_path = Path::new(&path);
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![Flow {
                id: "escalate".to_owned(),
                enabled: true,
                respond: Some(ResponseLadder {
                    reset: LadderReset::Day.into(),
                    steps: vec![
                        ResponseStep {
                            from_attempt: 1,
                            action: Some(response_step::Action::Block(BlockAction::default())),
                            ..ResponseStep::default()
                        },
                        ResponseStep {
                            from_attempt: 2,
                            action: Some(response_step::Action::Block(BlockAction {
                                suspend_package: true,
                                lockout_rest_of_day: true,
                                ..BlockAction::default()
                            })),
                            ..ResponseStep::default()
                        },
                    ],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let first = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.target".to_owned(),
                "escalate".to_owned(),
                "rule".to_owned(),
                1_704_153_600_000, // 2024-01-02T00:00:00Z
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(first.suspended_until_unix_ms, 0);

        let second = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.target".to_owned(),
                "escalate".to_owned(),
                "rule".to_owned(),
                1_704_153_660_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(second.suspended_until_unix_ms, 1_704_240_000_000); // 2024-01-03T00:00:00Z
        assert!(second.os_suspend);

        // Next day resets strike counters.
        let next_day = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                "com.example.target".to_owned(),
                "escalate".to_owned(),
                "rule".to_owned(),
                1_704_240_060_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(next_day.rule_blocks, 1);
        assert!(!next_day.os_suspend);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn suspend_flow(app: &str, block: BlockAction, gate: Option<Gate>) -> Flow {
        Flow {
            id: "bedtime".to_owned(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app.to_owned(),
                ..SelectorRef::default()
            }],
            gate,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(block)),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }
    }

    fn schedule_gate(start_minute: i32, end_minute: i32) -> Gate {
        Gate {
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    start_minute,
                    end_minute,
                    ..WeeklyWindow::default()
                }],
            })),
            ..Gate::default()
        }
    }

    #[test]
    fn bare_suspend_ends_when_the_condition_ends() {
        let path = dir("bare-suspend");
        let dir_path = Path::new(&path);
        let app = "com.chrisalexanderpop.lychnikon";
        // 2024-01-02 23:10 UTC is inside 23:00–23:20. 23:30 is outside.
        let inside = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let outside = 1_704_153_600_000 + (23 * 60 + 30) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![suspend_flow(
                app,
                BlockAction {
                    suspend_package: true,
                    ..BlockAction::default()
                },
                Some(schedule_gate(23 * 60, 23 * 60 + 20)),
            )],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let held = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(held.os_suspend);
        assert_eq!(held.suspended_until_unix_ms, 0);

        let during = active_package_suspensions(path.clone(), inside, Vec::new()).unwrap();
        assert_eq!(during.len(), 1);

        let mut off = bundle;
        off.flows[0].enabled = false;
        off.revision = 2;
        flow_edit::write_bundle(dir_path, &off.encode_to_vec()).unwrap();
        assert!(
            active_package_suspensions(path.clone(), inside, Vec::new())
                .unwrap()
                .is_empty()
        );

        off.flows[0].enabled = true;
        off.revision = 3;
        flow_edit::write_bundle(dir_path, &off.encode_to_vec()).unwrap();
        let again = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(again.os_suspend);
        assert_eq!(again.suspended_until_unix_ms, 0);
        assert!(
            active_package_suspensions(path.clone(), outside, Vec::new())
                .unwrap()
                .is_empty()
        );
        let released = read_store(dir_path).unwrap().unwrap().runtime.unwrap();
        let strike = released
            .strikes
            .iter()
            .find(|strike| strike.app_id == app)
            .unwrap();
        assert!(!strike.os_suspend);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn suspend_lockout_minutes_are_not_the_rest_of_the_day() {
        let path = dir("lockout-minutes");
        let dir_path = Path::new(&path);
        let app = "com.example.target";
        let now = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            settings: Some(lockin_proto::settings::v1::LockinSettings {
                day_starts_minute: 240,
                ..Default::default()
            }),
            flows: vec![suspend_flow(
                app,
                BlockAction {
                    suspend_package: true,
                    lockout_minutes: 15,
                    ..BlockAction::default()
                },
                None,
            )],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();
        let strike = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                now,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(strike.os_suspend);
        assert_eq!(strike.suspended_until_unix_ms, now + 15 * MINUTE_MS);
        assert_ne!(
            strike.suspended_until_unix_ms,
            lockin_policy::next_day_start_unix_ms(now, 0, 240)
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn every_app_suspend_ends_when_the_window_ends() {
        use lockin_proto::policy::v1::{SelectMode, TargetUniverse, UniverseDomain};

        let path = dir("every-app-window");
        let dir_path = Path::new(&path);
        let app = "com.chrisalexanderpop.lychnikon";
        let inside = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let outside = 1_704_153_600_000 + (23 * 60 + 30) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![Flow {
                id: "bedtime".to_owned(),
                enabled: true,
                select_mode: SelectMode::AllExceptListed.into(),
                universe: Some(TargetUniverse {
                    domain: UniverseDomain::InstalledApps.into(),
                    ..TargetUniverse::default()
                }),
                gate: Some(schedule_gate(23 * 60, 23 * 60 + 20)),
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        action: Some(response_step::Action::Block(BlockAction {
                            suspend_package: true,
                            ..BlockAction::default()
                        })),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();
        let held = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(held.os_suspend);
        assert_eq!(held.suspended_until_unix_ms, 0);
        assert_eq!(
            active_package_suspensions(path.clone(), inside, Vec::new())
                .unwrap()
                .len(),
            1
        );
        assert!(
            active_package_suspensions(path.clone(), outside, Vec::new())
                .unwrap()
                .is_empty()
        );
        let released = read_store(dir_path).unwrap().unwrap().runtime.unwrap();
        let strike = released
            .strikes
            .iter()
            .find(|strike| strike.app_id == app)
            .unwrap();
        assert!(!strike.os_suspend);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn window_holds_round_trip_keeps_the_bundle() {
        use lockin_proto::policy::v1::DelayPause;

        let path = dir("window-holds");
        let dir_path = Path::new(&path);
        let bundle = PolicyBundle {
            revision: 3,
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();
        let pause = RuntimeState {
            pauses: vec![DelayPause {
                flow_id: "editor".into(),
                ready_at_unix_ms: 15_000,
                target_key: "zen".into(),
            }],
            ..RuntimeState::default()
        };
        store_window_holds(path.clone(), pause.encode_to_vec()).unwrap();
        let runtime = RuntimeState::decode(read_runtime(path.clone()).unwrap().as_slice()).unwrap();
        assert_eq!(runtime.pauses[0].target_key, "zen");
        assert_eq!(runtime.state_revision, 1);
        let stored = read_store(dir_path).unwrap().unwrap();
        let saved = PolicyBundle::decode(stored.bundle_wire.as_slice()).unwrap();
        assert_eq!(saved.revision, 3);

        store_window_holds(path.clone(), pause.encode_to_vec()).unwrap();
        let again = RuntimeState::decode(read_runtime(path.clone()).unwrap().as_slice()).unwrap();
        assert_eq!(again.state_revision, 1);

        let lockout_only = RuntimeState {
            lockouts: vec![Lockout {
                flow_id: "editor".into(),
                until_unix_ms: 60_000,
                ..Lockout::default()
            }],
            ..RuntimeState::default()
        };
        store_window_holds(path.clone(), lockout_only.encode_to_vec()).unwrap();
        let replaced =
            RuntimeState::decode(read_runtime(path.clone()).unwrap().as_slice()).unwrap();
        assert_eq!(replaced.pauses.len(), 0);
        assert_eq!(replaced.lockouts[0].until_unix_ms, 60_000);
        assert_eq!(replaced.state_revision, 2);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn signal_ctx(now_unix_ms: i64, morning_done: bool) -> EvalContext {
        use lockin_proto::common::v1::{Value, value};
        use lockin_proto::extension::v1::SignalValue;

        EvalContext {
            now_unix_ms,
            trusted_unix_ms: now_unix_ms,
            signals: vec![SignalValue {
                extension_id: "example.prayer".to_owned(),
                signal_id: "morning_done".to_owned(),
                value: Some(Value {
                    kind: Some(value::Kind::BoolValue(morning_done)),
                }),
                ..SignalValue::default()
            }],
            ..EvalContext::default()
        }
    }

    #[test]
    fn bare_suspend_with_signal_condition_releases_when_false_and_apply_event_allows() {
        use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, value};
        use lockin_proto::policy::v1::SignalGate;

        let path = dir("signal-bare-suspend");
        let dir_path = Path::new(&path);
        let app = "com.example.target";
        let now = 1_704_153_600_000 + 8 * 60 * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![suspend_flow(
                app,
                BlockAction {
                    suspend_package: true,
                    lockout_minutes: 0,
                    lockout_rest_of_day: false,
                    ..BlockAction::default()
                },
                Some(Gate {
                    kind: Some(gate::Kind::Signal(SignalGate {
                        extension_id: "example.prayer".to_owned(),
                        signal_id: "morning_done".to_owned(),
                        comparison: Some(Comparison {
                            op: ComparisonOp::Eq.into(),
                            operand: Some(Value {
                                kind: Some(value::Kind::BoolValue(false)),
                            }),
                        }),
                        ..SignalGate::default()
                    })),
                    ..Gate::default()
                }),
            )],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let held = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                now,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(held.os_suspend);
        assert_eq!(held.suspended_until_unix_ms, 0);

        let while_active =
            active_package_suspensions(path.clone(), now, signal_ctx(now, false).encode_to_vec())
                .unwrap();
        assert_eq!(while_active.len(), 1);

        let mut ev = foreground_app_event(app);
        ev.at_unix_ms = now;
        ev.event_id = "fg-while-active".to_owned();
        let blocked = Transition::decode(
            apply_event(
                path.clone(),
                signal_ctx(now, false).encode_to_vec(),
                ev.encode_to_vec(),
                app.to_owned(),
                true,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(blocked.effects.len(), 1);

        let later = now + MINUTE_MS;
        let released = active_package_suspensions(
            path.clone(),
            later,
            signal_ctx(later, true).encode_to_vec(),
        )
        .unwrap();
        assert!(released.is_empty());

        let stored = read_store(dir_path).unwrap().unwrap().runtime.unwrap();
        let strike = stored.strikes.iter().find(|s| s.app_id == app).unwrap();
        assert!(!strike.os_suspend);
        assert_eq!(strike.suspended_until_unix_ms, 0);

        let mut ev_after = foreground_app_event(app);
        ev_after.at_unix_ms = later;
        ev_after.event_id = "fg-after-clear".to_owned();
        let allowed = Transition::decode(
            apply_event(
                path.clone(),
                signal_ctx(later, true).encode_to_vec(),
                ev_after.encode_to_vec(),
                app.to_owned(),
                true,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(allowed.effects.is_empty());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn bare_suspend_on_escalated_attempt_stays_while_condition_holds_then_releases() {
        use lockin_proto::policy::v1::WarnAction;

        let path = dir("escalated-bare-suspend");
        let dir_path = Path::new(&path);
        let app = "com.example.target";
        let inside = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let outside = 1_704_153_600_000 + (23 * 60 + 30) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![Flow {
                id: "escalate".to_owned(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: app.to_owned(),
                    ..SelectorRef::default()
                }],
                gate: Some(schedule_gate(23 * 60, 23 * 60 + 20)),
                respond: Some(ResponseLadder {
                    reset: LadderReset::Day.into(),
                    steps: vec![
                        ResponseStep {
                            from_attempt: 1,
                            action: Some(response_step::Action::Warn(WarnAction::default())),
                            ..ResponseStep::default()
                        },
                        ResponseStep {
                            from_attempt: 2,
                            action: Some(response_step::Action::Block(BlockAction {
                                suspend_package: true,
                                lockout_minutes: 0,
                                lockout_rest_of_day: false,
                                ..BlockAction::default()
                            })),
                            ..ResponseStep::default()
                        },
                    ],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let first = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "escalate".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(!first.os_suspend);

        let second = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "escalate".to_owned(),
                "rule".to_owned(),
                inside + 1_000,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(second.os_suspend);
        assert_eq!(second.suspended_until_unix_ms, 0);

        // Must stay suspended while still inside the schedule window.
        let active_inside =
            active_package_suspensions(path.clone(), inside + 2_000, Vec::new()).unwrap();
        assert_eq!(
            active_inside.len(),
            1,
            "escalated bare suspend must stay active while condition is true"
        );

        // Must release once outside the schedule window.
        let active_outside = active_package_suspensions(path.clone(), outside, Vec::new()).unwrap();
        assert!(active_outside.is_empty());
        let stored = read_store(dir_path).unwrap().unwrap().runtime.unwrap();
        let strike = stored.strikes.iter().find(|s| s.app_id == app).unwrap();
        assert!(!strike.os_suspend);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn suspend_with_lockout_stays_locked_after_condition_ends() {
        let path = dir("lockout-after-condition");
        let dir_path = Path::new(&path);
        let app = "com.example.target";
        let inside = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let after_window = 1_704_153_600_000 + (23 * 60 + 25) * MINUTE_MS;
        let after_lockout = 1_704_153_600_000 + (23 * 60 + 40) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            flows: vec![suspend_flow(
                app,
                BlockAction {
                    suspend_package: true,
                    lockout_minutes: 30,
                    ..BlockAction::default()
                },
                Some(schedule_gate(23 * 60, 23 * 60 + 20)),
            )],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let held = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(held.os_suspend);
        assert_eq!(held.suspended_until_unix_ms, inside + 30 * MINUTE_MS);

        // Schedule window ended at 23:20, but lockout lasts until 23:40.
        let during_lockout =
            active_package_suspensions(path.clone(), after_window, Vec::new()).unwrap();
        assert_eq!(during_lockout.len(), 1);

        let mut ev = foreground_app_event(app);
        ev.at_unix_ms = after_window;
        ev.event_id = "fg-locked".to_owned();
        let blocked = Transition::decode(
            apply_event(
                path.clone(),
                EvalContext {
                    now_unix_ms: after_window,
                    trusted_unix_ms: after_window,
                    ..EvalContext::default()
                }
                .encode_to_vec(),
                ev.encode_to_vec(),
                app.to_owned(),
                true,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(blocked.effects.len(), 1);
        assert_eq!(blocked.effects[0].flow_id, "package-strike-suspension");

        // Once lockout expires with condition still false, it releases.
        assert!(
            active_package_suspensions(path.clone(), after_lockout, Vec::new())
                .unwrap()
                .is_empty()
        );
        let stored = read_store(dir_path).unwrap().unwrap().runtime.unwrap();
        let strike = stored.strikes.iter().find(|s| s.app_id == app).unwrap();
        assert!(!strike.os_suspend);
        assert_eq!(strike.suspended_until_unix_ms, 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn bare_suspend_with_lock_date_time_releases_when_trusted_clock_moves_past_window() {
        use lockin_proto::commitment::v1::{AndroidProtections, Protections};

        let path = dir("lock-date-time-bare");
        let dir_path = Path::new(&path);
        let app = "com.example.target";
        let inside = 1_704_153_600_000 + (23 * 60 + 10) * MINUTE_MS;
        let outside = 1_704_153_600_000 + (23 * 60 + 30) * MINUTE_MS;
        let bundle = PolicyBundle {
            revision: 1,
            commitment: Some(Commitment {
                active_level_id: "locked".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "locked".to_owned(),
                    rank: 1,
                    protections: Some(Protections {
                        android: Some(AndroidProtections {
                            lock_date_time: true,
                            ..AndroidProtections::default()
                        }),
                        ..Protections::default()
                    }),
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            flows: vec![suspend_flow(
                app,
                BlockAction {
                    suspend_package: true,
                    lockout_minutes: 0,
                    ..BlockAction::default()
                },
                Some(schedule_gate(23 * 60, 23 * 60 + 20)),
            )],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &bundle.encode_to_vec()).unwrap();

        let held = PackageStrike::decode(
            record_package_strike(
                path.clone(),
                app.to_owned(),
                "bedtime".to_owned(),
                "rule".to_owned(),
                inside,
                0,
            )
            .unwrap()
            .as_slice(),
        )
        .unwrap();
        assert!(held.os_suspend);
        assert_eq!(held.suspended_until_unix_ms, 0);

        let trusted_inside = EvalContext {
            now_unix_ms: inside,
            trusted_unix_ms: inside,
            ..EvalContext::default()
        }
        .encode_to_vec();
        assert_eq!(
            active_package_suspensions(path.clone(), inside, trusted_inside)
                .unwrap()
                .len(),
            1
        );

        let trusted_outside = EvalContext {
            now_unix_ms: outside,
            trusted_unix_ms: outside,
            ..EvalContext::default()
        }
        .encode_to_vec();
        assert!(
            active_package_suspensions(path.clone(), outside, trusted_outside)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&path);
    }
}
