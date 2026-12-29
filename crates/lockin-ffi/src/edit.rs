//! One queued change, proved with the active level's barrier.
//!
//! Passing it writes that change and leaves the active level where it is.
//! A route wait is stamped on the item. The level-lower delay is not.

use std::path::Path;

use prost::Message;

use lockin_policy::{
    DISMISSED_OPEN_APPS, OpenAppChange, USER_OPEN_APPS, apply_alarm_op, apply_android_op,
    apply_flow_op, apply_linux_op, apply_network_op, apply_night_op, apply_protections_op,
    classify_alarms, classify_flow_delete, classify_flow_with_categories, classify_night,
    classify_open_app, invalid_flow_line_change, kind_label, pending_allowed_hosts,
    pending_buddy_browsing_off, pending_buddy_unlink, pending_upstream_change,
    pending_vpn_force_slot_off, pending_vpn_stop,
};
use lockin_proto::alarm::v1::AlarmPlans;
use lockin_proto::builtin::v1::AppsConfig;
use lockin_proto::commitment::v1::{EditOp, PendingEdit, PendingEdits, PendingKind, edit_op};
use lockin_proto::network::v1::{AllowedHost, NetworkPolicy};
use lockin_proto::night::v1::NightPlan;
use lockin_proto::policy::v1::{Flow, Profile};
use lockin_proto::sync::v1::{ItemClock, ItemKind, PolicyBundle};

use crate::protection::{self, prove_barrier};
use crate::{CoreError, decode_error, flow_edit};

const PENDING_NAME: &str = "pending_edits.pb";

/// What the editor should show after a save or a challenge step.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct EditOutcome {
    pub bundle: Vec<u8>,
    pub challenge_id: String,
    pub kind: String,
    pub sentence: String,
    pub entity: String,
    pub entity_id: String,
    pub wait_minutes: i32,
}

/// Writes the tighter and neutral parts of one flow. The remaining fields wait
/// together behind one challenge for this save.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `flow` is not a flow.
/// Returns [`CoreError::Transition`] for a changed invalid model threshold or when a challenge
/// is already queued.
/// Returns [`CoreError::Store`] when a file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_flow_edit(
    files_dir: String,
    flow: Vec<u8>,
    remove: bool,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let mut proposed =
        Flow::decode(flow.as_slice()).map_err(|error| decode_error("Flow", &error))?;
    lockin_policy::merge_keyword_selects(&mut proposed);
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let current = bundle.flows.iter().find(|flow| flow.id == proposed.id);
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    let (written, pending) = if remove {
        let current = current
            .cloned()
            .ok_or_else(|| protection::refused("unknown_flow"))?;
        let classified = classify_flow_delete(current, gated);
        (classified.written, classified.pending)
    } else {
        if let Some(field) = invalid_flow_line_change(current, &proposed) {
            return Err(invalid_flow_line(field));
        }
        let classified =
            classify_flow_with_categories(current, proposed, gated, bundle.categories.as_ref());
        (Some(classified.written), classified.pending)
    };
    if !pending.is_empty() && has_blocking_pending(dir, Some(&bundle)) {
        return Err(protection::refused("edit_pending"));
    }
    let flow_id = current.map(|flow| flow.id.clone()).unwrap_or_default();
    let bundle = if let Some(flow) = &written {
        flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), false).map_err(store)?
    } else {
        let encoded = current_flow(&bundle, &flow_id)?.encode_to_vec();
        flow_edit::apply_flow_edit(dir, &encoded, true).map_err(store)?
    };
    let queued = enqueue(dir, pending, now_unix_ms)?;
    Ok(outcome(bundle, queued.as_ref(), 0))
}

/// Writes the tighter and neutral parts of one night plan. A shorter night waits.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `plan` is not a night plan.
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_night_plan(
    files_dir: String,
    plan: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let proposed =
        NightPlan::decode(plan.as_slice()).map_err(|error| decode_error("NightPlan", &error))?;
    if let Some(setup) = &proposed.device_setup {
        let device_id = crate::sync_bridge::sync_device_id(files_dir.clone())?;
        if setup.device_id != device_id
            || setup.schedule_id.is_empty()
            || proposed.id != format!("{}@{device_id}", setup.schedule_id)
            || proposed.enabled
            || proposed.schedule_only
        {
            return Err(protection::refused("invalid_night_device"));
        }
        if setup.override_schedule
            && (!(0..1440).contains(&proposed.lights_out_minute)
                || !(0..1440).contains(&proposed.wake_minute)
                || proposed.wake_minute == proposed.lights_out_minute)
        {
            return Err(protection::refused("invalid_night_hours"));
        }
    } else if proposed.schedule_only && proposed.enabled {
        return Err(protection::refused("invalid_night_schedule"));
    }
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let current = bundle
        .night_plans
        .iter()
        .find(|plan| plan.id == proposed.id);
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    let classified = classify_night(current, proposed, gated);
    if !classified.pending.is_empty() && has_blocking_pending(dir, Some(&bundle)) {
        return Err(protection::refused("edit_pending"));
    }
    let stored = crate::bundle_store::apply_night_plan(
        files_dir.clone(),
        classified.written.encode_to_vec(),
    )?;
    let queued = enqueue(dir, classified.pending, now_unix_ms)?;
    Ok(outcome(stored, queued.as_ref(), 0))
}

/// Writes tighter and neutral alarm fields. An easier stop, or a shorter window, waits.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `plans` is not [`AlarmPlans`].
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_alarm_plans(
    files_dir: String,
    plans: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let proposed =
        AlarmPlans::decode(plans.as_slice()).map_err(|error| decode_error("AlarmPlans", &error))?;
    let dir = Path::new(&files_dir);
    let current = AlarmPlans::decode(
        crate::bundle_store::read_alarm_plans(files_dir.clone())
            .unwrap_or_default()
            .as_slice(),
    )
    .unwrap_or_default();
    let bundle = read_bundle(dir)?;
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    let classified = classify_alarms(&current.plans, proposed.plans, gated);
    if !classified.pending.is_empty() && has_blocking_pending(dir, Some(&bundle)) {
        return Err(protection::refused("edit_pending"));
    }
    let stored = AlarmPlans {
        plans: classified.written,
    };
    crate::bundle_store::apply_alarm_plans(files_dir.clone(), stored.encode_to_vec())?;
    let saved_ids: Vec<String> = stored
        .plans
        .iter()
        .filter(|plan| !plan.id.is_empty())
        .map(|plan| plan.id.clone())
        .collect();
    crate::alarm::rearm_saved(dir, &saved_ids)?;
    let queued = enqueue(dir, classified.pending, now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), queued.as_ref(), 0))
}

/// Queues one upstream change. The import itself waits until this challenge passes.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_upstream_edit(
    files_dir: String,
    upstream_id: String,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let edit = queue_one(dir, pending_upstream_change(&upstream_id), now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), Some(&edit), 0))
}

/// Queues turning off the Lock-In VPN while protection is active.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_vpn_stop_edit(files_dir: String, now_unix_ms: i64) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    if !crate::flows::protection_active(bundle.commitment.as_ref()) {
        return Ok(outcome(bundle.encode_to_vec(), None, 0));
    }
    let edit = queue_one(dir, pending_vpn_stop(), now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), Some(&edit), 0))
}

/// Queues releasing Lock-In's Always-on VPN slot while protection is active.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_vpn_force_slot_off(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    if !crate::flows::protection_active(bundle.commitment.as_ref()) {
        return Ok(outcome(bundle.encode_to_vec(), None, 0));
    }
    let edit = queue_one(dir, pending_vpn_force_slot_off(), now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), Some(&edit), 0))
}

/// Queues unlinking the buddy. The network call waits until this challenge passes.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_buddy_unlink(files_dir: String, now_unix_ms: i64) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    if !gated {
        return Ok(outcome(bundle.encode_to_vec(), None, 0));
    }
    let edit = queue_one(dir, pending_buddy_unlink(), now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), Some(&edit), 0))
}

/// Queues turning off buddy browsing and search visibility. The partnership update waits until
/// this challenge passes.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn begin_buddy_browsing_off(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    if !gated {
        return Ok(outcome(bundle.encode_to_vec(), None, 0));
    }
    let edit = queue_one(dir, pending_buddy_browsing_off(), now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), Some(&edit), 0))
}

/// Applies or queues `LinuxProtections` changes on `level_id` using `lockin_policy::classify_linux`.
///
/// Tightening changes apply immediately; loosening changes queue a barrier challenge while active.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `protections` is invalid protobuf, or
/// [`CoreError::Transition`] when the level is missing or another edit is already pending.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_linux_protections(
    files_dir: String,
    level_id: String,
    protections: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let proposed = lockin_proto::commitment::v1::LinuxProtections::decode(protections.as_slice())
        .map_err(|error| decode_error("LinuxProtections", &error))?;
    let dir = Path::new(&files_dir);
    let mut commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let gated = crate::flows::protection_active(Some(&commitment));
    let Some(level) = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == level_id)
    else {
        return Err(protection::refused("unknown_level"));
    };
    let current = level
        .protections
        .as_ref()
        .and_then(|p| p.linux.clone())
        .unwrap_or_default();
    let classified = lockin_policy::classify_linux(&level_id, &current, proposed, gated);
    if !classified.pending.is_empty() && has_blocking_pending(dir, None) {
        return Err(protection::refused("edit_pending"));
    }
    level.protections.get_or_insert_with(Default::default).linux = Some(classified.written);
    crate::bundle_store::store_commitment(&files_dir, commitment)?;
    let queued = enqueue(dir, classified.pending, now_unix_ms)?;
    let bytes = read_bundle_bytes(dir)?;
    Ok(outcome(bytes, queued.as_ref(), 0))
}

/// Applies or queues `MacProtections` changes on `level_id` using `classify_macos`.
///
/// # Errors
/// Decode or transition failure.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_mac_protections(
    files_dir: String,
    level_id: String,
    protections: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let proposed = lockin_proto::commitment::v1::MacProtections::decode(protections.as_slice())
        .map_err(|error| decode_error("MacProtections", &error))?;
    let dir = Path::new(&files_dir);
    let mut commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let gated = crate::flows::protection_active(Some(&commitment));
    let Some(level) = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == level_id)
    else {
        return Err(protection::refused("unknown_level"));
    };
    let current = level
        .protections
        .as_ref()
        .and_then(|p| p.macos.clone())
        .unwrap_or_default();
    let classified = lockin_policy::classify_macos(&level_id, &current, proposed, gated);
    if !classified.pending.is_empty() && has_blocking_pending(dir, None) {
        return Err(protection::refused("edit_pending"));
    }
    level.protections.get_or_insert_with(Default::default).macos = Some(classified.written);
    crate::bundle_store::store_commitment(&files_dir, commitment)?;
    let queued = enqueue(dir, classified.pending, now_unix_ms)?;
    let bytes = read_bundle_bytes(dir)?;
    Ok(outcome(bytes, queued.as_ref(), 0))
}

/// Writes a synced policy bundle. Protection on this device does not hold it.
///
/// A local challenge already waiting on this device keeps that one rule until
/// the challenge finishes or is discarded. Device-local guards stay.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `bundle` is not a policy bundle.
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_restore_bundle(
    files_dir: String,
    bundle: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let _ = now_unix_ms;
    let mut incoming = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    crate::sync_apply::normalize_bundle_keywords(&mut incoming);
    let dir = Path::new(&files_dir);
    let mut current = read_bundle(dir)?;
    crate::sync_apply::normalize_bundle_keywords(&mut current);
    drop_bundle_restores(dir)?;
    let mut written = incoming;
    crate::sync_apply::keep_device_local(&mut written, &current);
    keep_local_pending_flows(dir, &mut written, &current);
    let encoded = written.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(store)?;
    let _ = lockin_runtime::restore::write_synced_edits_mirror(dir, &written);
    Ok(outcome(encoded, None, 0))
}

/// Proves the active barrier and applies that one queued change.
///
/// A route wait stamps `eligible_at` and applies nothing. The active level stays.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `unknown_edit` when the id is not queued,
/// and with whatever the barrier refuses.
#[uniffi::export]
#[allow(clippy::too_many_arguments)]
#[allow(clippy::needless_pass_by_value)]
pub fn complete_edit(
    files_dir: String,
    edit_id: String,
    passphrase: String,
    sentence: String,
    grant: Vec<u8>,
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: String,
    utc_offset_minutes: i32,
    route_id: String,
    typed: String,
) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let mut queue = load_pending(dir);
    let Some(index) = queue.edits.iter().position(|edit| edit.id == edit_id) else {
        return Err(protection::refused("unknown_edit"));
    };
    let commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection::protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    if let Some(edit) = queue.edits.get(index)
        && edit.eligible_at_unix_ms > 0
        && now < edit.eligible_at_unix_ms
    {
        let remain = edit.eligible_at_unix_ms - now;
        let minutes = i32::try_from((remain + 59_999) / 60_000).unwrap_or(i32::MAX);
        return Ok(outcome(read_bundle_bytes(dir)?, Some(edit), minutes));
    }
    let ready = queue
        .edits
        .get(index)
        .is_some_and(|edit| edit.eligible_at_unix_ms > 0 && now >= edit.eligible_at_unix_ms);
    if !ready {
        let before = commitment.active_level_id.clone();
        let route_wait = prove_barrier(
            &files_dir,
            &commitment,
            &passphrase,
            &sentence,
            &grant,
            buddy_linked,
            now,
            &trusted_secret,
            utc_offset_minutes,
            &route_id,
            &typed,
        )?;
        let level_wait = protection::active_level(&commitment)
            .map_or(0, |level| level.lower_delay_minutes.max(0));
        let wait_minutes = route_wait.unwrap_or(level_wait);
        if wait_minutes > 0
            && let Some(edit) = queue.edits.get_mut(index)
        {
            edit.eligible_at_unix_ms = now.saturating_add(i64::from(wait_minutes) * 60_000);
            let shown = edit.clone();
            save_pending(dir, &queue)?;
            let after = crate::bundle_store::stored_commitment(&files_dir)?;
            if after.active_level_id != before {
                return Err(protection::refused("level_moved"));
            }
            return Ok(outcome(read_bundle_bytes(dir)?, Some(&shown), wait_minutes));
        }
        let after = crate::bundle_store::stored_commitment(&files_dir)?;
        if after.active_level_id != before {
            return Err(protection::refused("level_moved"));
        }
    }
    take_at(&files_dir, index)
}

fn take_edit(files_dir: &str, edit_id: &str) -> Result<EditOutcome, CoreError> {
    let queue = load_pending(Path::new(files_dir));
    let Some(index) = queue.edits.iter().position(|edit| edit.id == edit_id) else {
        return Err(protection::refused("unknown_edit"));
    };
    take_at(files_dir, index)
}

fn take_at(files_dir: &str, index: usize) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(files_dir);
    let mut queue = load_pending(dir);
    if index >= queue.edits.len() {
        return Err(protection::refused("unknown_edit"));
    }
    let edit = queue.edits.remove(index);
    save_pending(dir, &queue)?;
    let bundle = apply_queued(files_dir, &edit)?;
    let next = queue.edits.first().cloned();
    Ok(outcome(bundle, next.as_ref(), 0))
}

/// Proves an NFC tag and applies that one queued change. The level stays.
///
/// # Errors
///
/// Returns the same refusals as presenting the tag, plus `unknown_edit`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn complete_edit_nfc(
    files_dir: String,
    edit_id: String,
    payload: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let before = commitment.active_level_id.clone();
    crate::nfc_key::confirm_nfc(&commitment, &payload, now_unix_ms)?;
    let outcome = take_edit(&files_dir, &edit_id)?;
    let after = crate::bundle_store::stored_commitment(&files_dir)?;
    if after.active_level_id != before {
        return Err(protection::refused("level_moved"));
    }
    Ok(outcome)
}

/// Proves a QR code and applies that one queued change. The level stays.
///
/// # Errors
///
/// Returns the same refusals as presenting the code, plus `unknown_edit`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn complete_edit_qr(
    files_dir: String,
    edit_id: String,
    payload: String,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let before = commitment.active_level_id.clone();
    crate::qr_key::confirm_qr(&commitment, &payload, now_unix_ms)?;
    let outcome = take_edit(&files_dir, &edit_id)?;
    let after = crate::bundle_store::stored_commitment(&files_dir)?;
    if after.active_level_id != before {
        return Err(protection::refused("level_moved"));
    }
    Ok(outcome)
}

/// Drops the queued change on screen. The level stays, and anything already written stays.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `unknown_edit` when the id is not queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn cancel_pending_edit(files_dir: String, edit_id: String) -> Result<EditOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let mut queue = load_pending(dir);
    if edit_id.is_empty() {
        queue.edits.clear();
        save_pending(dir, &queue)?;
        return Ok(outcome(read_bundle_bytes(dir)?, None, 0));
    }
    let Some(index) = queue.edits.iter().position(|edit| edit.id == edit_id) else {
        return Err(protection::refused("unknown_edit"));
    };
    let dropped = queue.edits.remove(index);
    save_pending(dir, &queue)?;
    if dropped.id.starts_with("sync-") {
        stamp_kept_sync_flows(dir, &dropped)?;
    }
    let next = queue.edits.first().cloned();
    Ok(outcome(read_bundle_bytes(dir)?, next.as_ref(), 0))
}

fn stamp_kept_sync_flows(dir: &Path, edit: &PendingEdit) -> Result<(), CoreError> {
    let mut bundle = read_bundle(dir)?;
    let mut ids = Vec::new();
    if let Some(op) = edit.op.as_ref()
        && op.entity == "flow"
        && !op.entity_id.is_empty()
    {
        ids.push(op.entity_id.clone());
    }
    for extra in &edit.extra_ops {
        if extra.entity == "flow" && !extra.entity_id.is_empty() {
            ids.push(extra.entity_id.clone());
        }
    }
    if ids.is_empty() {
        return Ok(());
    }
    let device_id =
        crate::sync_bridge::sync_device_id(dir.to_string_lossy().into_owned()).unwrap_or_default();
    let trusted = crate::clock::trusted_clock(dir.to_string_lossy().into_owned()).instant_unix_ms;
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        });
    let now = if trusted > 0 { trusted } else { wall };
    let kind = i32::from(ItemKind::Flow);
    for id in ids {
        if let Some(clock) = bundle
            .clocks
            .iter_mut()
            .find(|clock| clock.kind == kind && clock.item_id == id)
        {
            clock.lamport = clock.lamport.saturating_add(1);
            clock.origin_device_id.clone_from(&device_id);
            clock.updated_at_unix_ms = now;
        } else {
            bundle.clocks.push(ItemClock {
                item_id: id,
                kind,
                lamport: 1,
                origin_device_id: device_id.clone(),
                updated_at_unix_ms: now,
            });
        }
    }
    write_policy(dir, &bundle)?;
    Ok(())
}

fn apply_queued(files_dir: &str, edit: &PendingEdit) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(files_dir);
    let Some(op) = edit.op.as_ref() else {
        return read_bundle_bytes(dir);
    };
    let same_flow = op.entity == "flow"
        && edit
            .extra_ops
            .iter()
            .all(|extra| extra.entity == "flow" && extra.entity_id == op.entity_id);
    if !edit.extra_ops.is_empty() && same_flow {
        return apply_flow_queued(dir, op, &edit.extra_ops);
    }
    if !edit.extra_ops.is_empty() {
        apply_one(files_dir, op, edit.requested_at_unix_ms)?;
        for extra in &edit.extra_ops {
            apply_one(files_dir, extra, edit.requested_at_unix_ms)?;
        }
        return read_bundle_bytes(dir);
    }
    apply_one(files_dir, op, edit.requested_at_unix_ms)
}

fn apply_one(
    files_dir: &str,
    op: &EditOp,
    requested_at_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(files_dir);
    match op.entity.as_str() {
        "flow" => apply_flow_queued(dir, op, &[]),
        "night" => apply_night_queued(files_dir, op),
        "alarm" => apply_alarm_queued(files_dir, op),
        "android" | "network" | "linux" | "protections" => apply_protection_queued(files_dir, op),
        "extension" => {
            crate::installed::remove_extension_now(files_dir, &op.entity_id, requested_at_unix_ms)?;
            read_bundle_bytes(dir)
        }
        "browser" => {
            crate::unknown_browser::drop_browser_now(dir, &op.entity_id)?;
            read_bundle_bytes(dir)
        }
        "upstream" => {
            crate::net::arm_upstream_pass();
            read_bundle_bytes(dir)
        }
        "vpn_stop" => {
            crate::net::arm_vpn_stop_pass();
            read_bundle_bytes(dir)
        }
        "vpn_force_slot" => {
            crate::net::arm_vpn_force_slot_pass();
            read_bundle_bytes(dir)
        }
        "apps" => apply_apps_queued(dir, op),
        "buddy" => read_bundle_bytes(dir),
        "web" => {
            let Some(edit_op::Body::SetBool(value)) = op.body else {
                return read_bundle_bytes(dir);
            };
            crate::bundle_edit::set_require_extension(dir, value)
        }
        "profile" => apply_profile_queued(dir, op),
        "bundle" => apply_bundle_queued(dir, op),
        "active-level" => apply_active_level(dir, op),
        "network_allow" => apply_network_allow_queued(dir, op),
        "list_allow" => apply_list_allow_queued(dir, op),
        "block_release" => {
            crate::block_release::apply_queued_release(files_dir, op, requested_at_unix_ms)?;
            read_bundle_bytes(dir)
        }
        _ => read_bundle_bytes(dir),
    }
}

fn apply_active_level(dir: &Path, op: &EditOp) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::SetString(id)) = op.body.as_ref() else {
        return read_bundle_bytes(dir);
    };
    let mut bundle = read_bundle(dir)?;
    if let Some(commitment) = bundle.commitment.as_mut() {
        commitment.active_level_id.clone_from(id);
        let rank = commitment
            .levels
            .iter()
            .find(|level| level.id == *id)
            .map_or(0, |level| level.rank);
        if rank > 0 {
            commitment.pending_activation = None;
        }
    }
    write_policy(dir, &bundle)
}

/// Writes the restored bundle bytes. Keeps the local commitment so the level stays.
fn apply_bundle_queued(
    dir: &Path,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::Replace(bytes)) = op.body.as_ref() else {
        return read_bundle_bytes(dir);
    };
    let mut incoming = PolicyBundle::decode(bytes.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let current = read_bundle(dir)?;
    incoming.commitment = current.commitment;
    incoming.revision = incoming.revision.max(current.revision).saturating_add(1);
    let _ = lockin_runtime::restore::write_synced_edits_mirror(dir, &incoming);
    write_policy(dir, &incoming)
}

/// Writes the profile stored on a passed challenge, including a disable, a narrower
/// schedule, and an earlier auto-off. The saved-edits copy is updated too.
fn apply_profile_queued(
    dir: &Path,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::Replace(bytes)) = op.body.as_ref() else {
        return read_bundle_bytes(dir);
    };
    if op.field_path != "profile" {
        return read_bundle_bytes(dir);
    }
    let Ok(incoming) = Profile::decode(bytes.as_slice()) else {
        return read_bundle_bytes(dir);
    };
    if incoming.id.is_empty() {
        return read_bundle_bytes(dir);
    }
    let mut bundle = read_bundle(dir)?;
    match bundle
        .profiles
        .iter()
        .position(|item| item.id == incoming.id)
    {
        Some(index) => bundle.profiles[index].clone_from(&incoming),
        None => bundle.profiles.push(incoming.clone()),
    }
    bundle.revision = bundle.revision.saturating_add(1);
    let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec()).map_err(store)?;
    let saved = incoming;
    crate::bundle_edit::record(dir, |edits| {
        match edits.profiles.iter().position(|item| item.id == saved.id) {
            Some(index) => edits.profiles[index].clone_from(&saved),
            None => edits.profiles.push(saved.clone()),
        }
    })?;
    Ok(encoded)
}

/// Leaves one app open, or takes a user add or a curated default off that list.
///
/// Adding an app, or putting a default back, waits while protection is on.
/// Taking one off writes now. Lock-In, the home app, and the other hard pins cannot be removed.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `required_app` when the package is not a user add
/// or a curated default.
/// Returns [`CoreError::Transition`] with `edit_pending` when a challenge is already queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_open_app(
    files_dir: String,
    package_id: String,
    label: String,
    include: bool,
    default_app: bool,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    if package_id.is_empty() {
        return Err(protection::refused("missing_app"));
    }
    let dir = Path::new(&files_dir);
    let mut bundle = read_bundle(dir)?;
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    let change = {
        let config = bundle.apps.get_or_insert_with(AppsConfig::default);
        open_change(&package_id, include, default_app, config)?
    };
    let Some(change) = change else {
        return Ok(outcome(bundle.encode_to_vec(), None, 0));
    };
    let decision = classify_open_app(&package_id, &label, change, gated);
    if !decision.apply_now && has_blocking_pending(dir, Some(&bundle)) {
        return Err(protection::refused("edit_pending"));
    }
    if decision.apply_now {
        let config = bundle.apps.get_or_insert_with(AppsConfig::default);
        apply_open_op(config, &decision.draft.op);
        bundle.revision = bundle.revision.saturating_add(1);
        let bytes = write_policy(dir, &bundle)?;
        return Ok(outcome(bytes, None, 0));
    }
    let queued = enqueue(dir, vec![decision.draft], now_unix_ms)?;
    Ok(outcome(bundle.encode_to_vec(), queued.as_ref(), 0))
}

/// Adds and/or removes user-approved domain allow overrides on `PolicyBundle.network.allowed_hosts`.
///
/// Removing entries tightens filtering and writes immediately. Adding entries loosens filtering
/// and queues one single `PendingEdit` batch challenge when Device Protection is active.
///
/// Both `add_hosts` and `remove_hosts` are encoded `NetworkPolicy` messages whose
/// `allowed_hosts` repeated field carries the `(host, app_id)` entries.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when either payload cannot be decoded.
/// Returns [`CoreError::Transition`] with `edit_pending` when another challenge is queued.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_allowed_hosts(
    files_dir: String,
    add_hosts: Vec<u8>,
    remove_hosts: Vec<u8>,
    now_unix_ms: i64,
) -> Result<EditOutcome, CoreError> {
    let add_msg = if add_hosts.is_empty() {
        NetworkPolicy::default()
    } else {
        NetworkPolicy::decode(add_hosts.as_slice())
            .map_err(|error| decode_error("NetworkPolicy", &error))?
    };
    let remove_msg = if remove_hosts.is_empty() {
        NetworkPolicy::default()
    } else {
        NetworkPolicy::decode(remove_hosts.as_slice())
            .map_err(|error| decode_error("NetworkPolicy", &error))?
    };
    let adds = normalize_allowed_hosts(&add_msg.allowed_hosts);
    let removes = normalize_allowed_hosts(&remove_msg.allowed_hosts);
    let dir = Path::new(&files_dir);
    let mut bundle = read_bundle(dir)?;
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());

    let mut changed = false;
    if !removes.is_empty()
        && let Some(network) = bundle.network.as_mut()
    {
        let before = network.allowed_hosts.len();
        network.allowed_hosts.retain(|existing| {
            let norm = normalize_one(existing);
            !removes.iter().any(|r| norm.as_ref() == Some(r))
        });
        if network.allowed_hosts.len() != before {
            changed = true;
        }
    }

    let existing = bundle
        .network
        .as_ref()
        .map(|n| normalize_allowed_hosts(&n.allowed_hosts))
        .unwrap_or_default();
    let to_add: Vec<AllowedHost> = adds
        .into_iter()
        .filter(|candidate| !already_covered(&existing, candidate))
        .collect();

    if !to_add.is_empty() && gated && has_blocking_pending(dir, Some(&bundle)) {
        return Err(protection::refused("edit_pending"));
    }
    if !to_add.is_empty() && !gated {
        let network = bundle.network.get_or_insert_with(NetworkPolicy::default);
        merge_allowed_hosts(&mut network.allowed_hosts, &to_add);
        changed = true;
    }

    let bytes = if changed {
        bundle.revision = bundle.revision.saturating_add(1);
        let written = write_policy(dir, &bundle)?;
        sync_live_allowed_hosts(&bundle);
        written
    } else {
        bundle.encode_to_vec()
    };

    if !to_add.is_empty() && gated {
        let queued = enqueue(dir, vec![pending_allowed_hosts(&to_add)], now_unix_ms)?;
        return Ok(outcome(bytes, queued.as_ref(), 0));
    }

    Ok(outcome(bytes, None, 0))
}

fn apply_list_allow_queued(
    dir: &Path,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::Replace(bytes)) = op.body.as_ref() else {
        return read_bundle_bytes(dir);
    };
    let incoming = lockin_proto::builtin::v1::WebConfig::decode(bytes.as_slice())
        .map_err(|error| decode_error("WebConfig", &error))?;
    crate::bundle_edit::merge_saved_list_allows(dir, &incoming)
}

fn apply_network_allow_queued(
    dir: &Path,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let Some(edit_op::Body::Replace(payload)) = op.body.as_ref() else {
        return read_bundle_bytes(dir);
    };
    let incoming = NetworkPolicy::decode(payload.as_slice())
        .map_err(|error| decode_error("NetworkPolicy", &error))?;
    let to_add = normalize_allowed_hosts(&incoming.allowed_hosts);
    if to_add.is_empty() {
        return read_bundle_bytes(dir);
    }
    let mut bundle = read_bundle(dir)?;
    let network = bundle.network.get_or_insert_with(NetworkPolicy::default);
    merge_allowed_hosts(&mut network.allowed_hosts, &to_add);
    bundle.revision = bundle.revision.saturating_add(1);
    let written = write_policy(dir, &bundle)?;
    sync_live_allowed_hosts(&bundle);
    Ok(written)
}

fn sync_live_allowed_hosts(bundle: &PolicyBundle) {
    let entries: Vec<(String, String)> = bundle
        .network
        .as_ref()
        .map(|network| {
            network
                .allowed_hosts
                .iter()
                .map(|entry| (entry.host.clone(), entry.app_id.clone()))
                .collect()
        })
        .unwrap_or_default();
    let _ = crate::net::with_live(|session, _scratch| {
        session.set_allowed_hosts(&entries);
        Ok(())
    });
}

fn normalize_one(entry: &AllowedHost) -> Option<AllowedHost> {
    let host = entry.host.trim().trim_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host.len() > 255
        || !host.is_ascii()
        || host.bytes().any(|b| b.is_ascii_whitespace() || b == b'/')
    {
        return None;
    }
    Some(AllowedHost {
        host,
        app_id: entry.app_id.trim().to_owned(),
    })
}

fn normalize_allowed_hosts(raw: &[AllowedHost]) -> Vec<AllowedHost> {
    let mut out: Vec<AllowedHost> = Vec::new();
    for entry in raw {
        let Some(norm) = normalize_one(entry) else {
            continue;
        };
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

fn already_covered(existing: &[AllowedHost], candidate: &AllowedHost) -> bool {
    existing.iter().any(|cur| {
        cur.host == candidate.host && (cur.app_id.is_empty() || cur.app_id == candidate.app_id)
    })
}

fn merge_allowed_hosts(target: &mut Vec<AllowedHost>, additions: &[AllowedHost]) {
    let mut current = normalize_allowed_hosts(target);
    for entry in additions {
        if already_covered(&current, entry) {
            continue;
        }
        if entry.app_id.is_empty() {
            current.retain(|cur| cur.host != entry.host);
        }
        current.push(entry.clone());
    }
    current.sort_by(|a, b| a.host.cmp(&b.host).then_with(|| a.app_id.cmp(&b.app_id)));
    *target = current;
}

fn open_change(
    package_id: &str,
    include: bool,
    default_app: bool,
    config: &AppsConfig,
) -> Result<Option<OpenAppChange>, CoreError> {
    let in_user = config.user_open_app_ids.iter().any(|id| id == package_id);
    let dismissed = config
        .dismissed_open_app_ids
        .iter()
        .any(|id| id == package_id);
    let pinned = config.pinned_open_app_ids.iter().any(|id| id == package_id);
    if include {
        if default_app {
            if !dismissed && pinned {
                return Ok(None);
            }
            return Ok(Some(OpenAppChange::RestoreDefault));
        }
        if in_user || pinned {
            return Ok(None);
        }
        return Ok(Some(OpenAppChange::AddUser));
    }
    if default_app {
        if dismissed && !in_user && !pinned {
            return Ok(None);
        }
        return Ok(Some(OpenAppChange::DismissDefault));
    }
    if in_user {
        return Ok(Some(OpenAppChange::RemoveUser));
    }
    Err(protection::refused("required_app"))
}

fn apply_apps_queued(
    dir: &Path,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    if op.field_path == "app_list" {
        return crate::app_lists::apply_app_list_op(dir, op);
    }
    if op.field_path == "strike_policy" {
        return crate::runtime::apply_strike_policy_op(dir, op);
    }
    let mut bundle = read_bundle(dir)?;
    let config = bundle.apps.get_or_insert_with(AppsConfig::default);
    apply_open_op(config, op);
    bundle.revision = bundle.revision.saturating_add(1);
    write_policy(dir, &bundle)
}

fn apply_open_op(config: &mut AppsConfig, op: &lockin_proto::commitment::v1::EditOp) {
    let id = op.entity_id.as_str();
    if id.is_empty() {
        return;
    }
    let Some(body) = op.body.as_ref() else {
        return;
    };
    match (op.field_path.as_str(), body) {
        (USER_OPEN_APPS, edit_op::Body::AddString(_)) => {
            push_id(&mut config.user_open_app_ids, id);
            push_id(&mut config.pinned_open_app_ids, id);
        }
        (USER_OPEN_APPS, edit_op::Body::RemoveString(_)) => {
            config.user_open_app_ids.retain(|item| item != id);
            drop_pin(config, id);
        }
        (DISMISSED_OPEN_APPS, edit_op::Body::AddString(_)) => {
            push_id(&mut config.dismissed_open_app_ids, id);
            config.user_open_app_ids.retain(|item| item != id);
            drop_pin(config, id);
        }
        (DISMISSED_OPEN_APPS, edit_op::Body::RemoveString(_)) => {
            config.dismissed_open_app_ids.retain(|item| item != id);
            push_id(&mut config.pinned_open_app_ids, id);
        }
        _ => {}
    }
}

fn push_id(ids: &mut Vec<String>, id: &str) {
    if !ids.iter().any(|item| item == id) {
        ids.push(id.to_owned());
    }
}

fn drop_pin(config: &mut AppsConfig, id: &str) {
    if id == "dev.lockin.v2" || id == "dev.lockin.app" {
        return;
    }
    config.pinned_open_app_ids.retain(|item| item != id);
}

fn write_policy(dir: &Path, bundle: &PolicyBundle) -> Result<Vec<u8>, CoreError> {
    let bytes = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &bytes).map_err(store)?;
    Ok(bytes)
}

fn apply_flow_queued(dir: &Path, op: &EditOp, extra_ops: &[EditOp]) -> Result<Vec<u8>, CoreError> {
    let bundle = read_bundle(dir)?;
    let Some(mut flow) = bundle
        .flows
        .iter()
        .find(|flow| flow.id == op.entity_id)
        .cloned()
    else {
        return Ok(bundle.encode_to_vec());
    };
    if matches!(op.body, Some(edit_op::Body::DeleteEntity(true))) {
        return flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), true).map_err(store);
    }
    for op in std::iter::once(op).chain(extra_ops) {
        if matches!(op.field_path.as_str(), "falcons_line" | "five_class_line")
            && let Some(edit_op::Body::SetOptionalDouble(value)) = op.body
            // Validate before f64-to-f32 conversion, and accept only the documented clear sentinel.
            && !matches!(value, -1.0)
            && !(0.0..=1.0).contains(&value)
        {
            return Err(invalid_flow_line(&op.field_path));
        }
        apply_flow_op(&mut flow, op);
    }
    flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), false).map_err(store)
}

fn invalid_flow_line(field: &str) -> CoreError {
    protection::refused(&format!("invalid_vision_threshold:{field}"))
}

fn apply_night_queued(
    files_dir: &str,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(files_dir);
    let bundle = read_bundle(dir)?;
    if matches!(
        op.body,
        Some(lockin_proto::commitment::v1::edit_op::Body::DeleteEntity(
            true
        ))
    ) {
        let mut bundle = bundle;
        bundle.night_plans.retain(|plan| plan.id != op.entity_id);
        bundle.revision += 1;
        let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec()).map_err(store)?;
        crate::bundle_edit::record(dir, |edits| {
            edits.night_plans.retain(|plan| plan.id != op.entity_id);
        })?;
        return Ok(encoded);
    }
    let Some(mut plan) = bundle
        .night_plans
        .iter()
        .find(|plan| plan.id == op.entity_id)
        .cloned()
    else {
        return Ok(bundle.encode_to_vec());
    };
    apply_night_op(&mut plan, op);
    crate::bundle_store::apply_night_plan(files_dir.to_owned(), plan.encode_to_vec())
}

fn apply_alarm_queued(
    files_dir: &str,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let mut plans =
        AlarmPlans::decode(crate::bundle_store::read_alarm_plans(files_dir.to_owned())?.as_slice())
            .unwrap_or_default();
    if matches!(
        op.body,
        Some(lockin_proto::commitment::v1::edit_op::Body::DeleteEntity(
            true
        ))
    ) {
        plans.plans.retain(|plan| plan.id != op.entity_id);
    } else if let Some(plan) = plans.plans.iter_mut().find(|plan| plan.id == op.entity_id) {
        apply_alarm_op(plan, op);
    }
    crate::bundle_store::apply_alarm_plans(files_dir.to_owned(), plans.encode_to_vec())?;
    read_bundle_bytes(Path::new(files_dir))
}

fn apply_protection_queued(
    files_dir: &str,
    op: &lockin_proto::commitment::v1::EditOp,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = crate::bundle_store::stored_commitment(files_dir)?;
    let Some(level) = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == op.entity_id)
    else {
        return Err(protection::refused("unknown_level"));
    };
    let protections = level.protections.get_or_insert_with(Default::default);
    match op.entity.as_str() {
        "android" => apply_android_op(protections.android.get_or_insert_with(Default::default), op),
        "network" => apply_network_op(protections.network.get_or_insert_with(Default::default), op),
        "linux" => apply_linux_op(protections.linux.get_or_insert_with(Default::default), op),
        "protections" => {
            apply_protections_op(protections, op);
            if op.field_path == "protect_app_overwrite"
                && matches!(op.body, Some(edit_op::Body::SetBool(false)))
                && let Some(off) = commitment.levels.iter_mut().find(|l| l.id == "off")
                && let Some(off_prot) = off.protections.as_mut()
            {
                off_prot.protect_app_overwrite = false;
            }
        }
        _ => {}
    }
    crate::bundle_store::store_commitment(files_dir, commitment)?;
    read_bundle_bytes(Path::new(files_dir))
}

fn keep_local_pending_flows(dir: &Path, written: &mut PolicyBundle, current: &PolicyBundle) {
    let queue = load_pending(dir);
    let kind = i32::from(ItemKind::Flow);
    for edit in &queue.edits {
        if edit.id.starts_with("sync-") {
            continue;
        }
        let mut ids = Vec::new();
        if let Some(op) = edit.op.as_ref()
            && op.entity == "flow"
            && !op.entity_id.is_empty()
        {
            ids.push(op.entity_id.clone());
        }
        for extra in &edit.extra_ops {
            if extra.entity == "flow" && !extra.entity_id.is_empty() {
                ids.push(extra.entity_id.clone());
            }
        }
        for id in ids {
            let Some(local) = current.flows.iter().find(|flow| flow.id == id) else {
                continue;
            };
            if let Some(slot) = written.flows.iter_mut().find(|flow| flow.id == id) {
                *slot = local.clone();
            } else {
                written.flows.push(local.clone());
            }
            written
                .tombstones
                .retain(|tomb| !(tomb.kind == kind && tomb.item_id == id));
            written
                .clocks
                .retain(|clock| !(clock.kind == kind && clock.item_id == id));
            if let Some(clock) = current
                .clocks
                .iter()
                .find(|clock| clock.kind == kind && clock.item_id == id)
            {
                written.clocks.push(clock.clone());
            }
        }
    }
}

fn drop_bundle_restores(dir: &Path) -> Result<(), CoreError> {
    let mut queue = load_pending(dir);
    let before = queue.edits.len();
    queue.edits.retain(|edit| {
        let is_bundle = edit.op.as_ref().is_some_and(|op| op.entity == "bundle");
        let is_sync_hold = edit.id.starts_with("sync-") && edit.eligible_at_unix_ms <= 0;
        !is_bundle && !is_sync_hold
    });
    if queue.edits.len() != before {
        save_pending(dir, &queue)?;
    }
    Ok(())
}

pub(crate) fn has_blocking_pending(dir: &Path, bundle: Option<&PolicyBundle>) -> bool {
    let mut queue = load_pending(dir);
    if queue.edits.is_empty() {
        return false;
    }
    let before = queue.edits.len();
    queue.edits.retain(|edit| {
        if edit.op.is_none() && edit.extra_ops.is_empty() {
            return false;
        }
        let is_bundle = edit.op.as_ref().is_some_and(|op| op.entity == "bundle");
        let is_sync_hold = edit.id.starts_with("sync-") && edit.eligible_at_unix_ms <= 0;
        if is_bundle || is_sync_hold {
            return false;
        }
        if let Some(bundle) = bundle
            && let Some(op) = edit.op.as_ref()
            && op.entity == "flow"
            && edit.extra_ops.is_empty()
            && !op.entity_id.is_empty()
            && !bundle.flows.iter().any(|flow| flow.id == op.entity_id)
        {
            return false;
        }
        true
    });
    if queue.edits.len() != before {
        let _ = save_pending(dir, &queue);
    }
    !queue.edits.is_empty()
}

pub(crate) fn queue_one(
    dir: &Path,
    draft: lockin_policy::PendingDraft,
    now_unix_ms: i64,
) -> Result<PendingEdit, CoreError> {
    if has_blocking_pending(dir, None) {
        return Err(protection::refused("edit_pending"));
    }
    enqueue(dir, vec![draft], now_unix_ms)?.ok_or_else(|| protection::refused("empty_edit"))
}

pub(crate) fn edit_challenge(edit: &PendingEdit) -> CoreError {
    let kind = PendingKind::try_from(edit.kind).unwrap_or(PendingKind::Unspecified);
    let label = if edit.kind == 0 {
        String::new()
    } else {
        kind_label(kind).to_owned()
    };
    let entity = edit
        .op
        .as_ref()
        .map(|op| op.entity.clone())
        .unwrap_or_default();
    CoreError::Transition {
        reason: format!(
            "EDIT_CHALLENGE\n{}\n{}\n0\n{}\n{}",
            edit.id, label, entity, edit.sentence
        ),
    }
}

pub(crate) fn enqueue(
    dir: &Path,
    pending: Vec<lockin_policy::PendingDraft>,
    now_unix_ms: i64,
) -> Result<Option<PendingEdit>, CoreError> {
    let mut pending = pending.into_iter();
    let Some(first) = pending.next() else {
        return Ok(None);
    };
    let mut queue = load_pending(dir);
    let start = queue.edits.len();
    let mut edit = PendingEdit {
        id: format!("edit-{now_unix_ms}-{start}"),
        sentence: first.sentence,
        kind: first.kind.into(),
        requested_at_unix_ms: now_unix_ms,
        ..PendingEdit::default()
    };
    if first.op.entity == "flow"
        && pending
            .as_slice()
            .iter()
            .all(|draft| draft.op.entity == "flow" && draft.op.entity_id == first.op.entity_id)
    {
        for draft in pending.by_ref() {
            if draft.kind == PendingKind::Loosen {
                edit.kind = PendingKind::Loosen.into();
            }
            if !edit.sentence.lines().any(|line| line == draft.sentence) {
                if !edit.sentence.is_empty() {
                    edit.sentence.push('\n');
                }
                edit.sentence.push_str(&draft.sentence);
            }
            edit.extra_ops.push(draft.op);
        }
    }
    edit.op = Some(first.op);
    queue.edits.push(edit);
    // Non-flow callers keep their existing per-item queue.
    for (index, draft) in (start + 1..).zip(pending) {
        queue.edits.push(PendingEdit {
            id: format!("edit-{now_unix_ms}-{index}"),
            sentence: draft.sentence,
            kind: draft.kind.into(),
            op: Some(draft.op),
            requested_at_unix_ms: now_unix_ms,
            ..PendingEdit::default()
        });
    }
    save_pending(dir, &queue)?;
    Ok(queue.edits.get(start).cloned())
}

pub(crate) fn outcome(
    bundle: Vec<u8>,
    edit: Option<&PendingEdit>,
    wait_minutes: i32,
) -> EditOutcome {
    let Some(edit) = edit else {
        return EditOutcome {
            bundle,
            ..EditOutcome::default()
        };
    };
    let kind = PendingKind::try_from(edit.kind).unwrap_or(PendingKind::Unspecified);
    EditOutcome {
        bundle,
        challenge_id: edit.id.clone(),
        kind: if edit.kind == 0 {
            String::new()
        } else {
            kind_label(kind).to_owned()
        },
        sentence: edit.sentence.clone(),
        entity: edit
            .op
            .as_ref()
            .map(|op| op.entity.clone())
            .unwrap_or_default(),
        entity_id: edit
            .op
            .as_ref()
            .map(|op| op.entity_id.clone())
            .unwrap_or_default(),
        wait_minutes,
    }
}

fn current_flow<'a>(bundle: &'a PolicyBundle, id: &str) -> Result<&'a Flow, CoreError> {
    bundle
        .flows
        .iter()
        .find(|flow| flow.id == id)
        .ok_or_else(|| protection::refused("unknown_flow"))
}

fn read_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = read_bundle_bytes(dir)?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

pub(crate) fn read_bundle_bytes(dir: &Path) -> Result<Vec<u8>, CoreError> {
    flow_edit::read_bundle(dir).map_err(store)
}

pub(crate) fn load_pending(dir: &Path) -> PendingEdits {
    let bytes = std::fs::read(dir.join(PENDING_NAME)).unwrap_or_default();
    PendingEdits::decode(bytes.as_slice()).unwrap_or_default()
}

fn save_pending(dir: &Path, queue: &PendingEdits) -> Result<(), CoreError> {
    std::fs::write(dir.join(PENDING_NAME), queue.encode_to_vec()).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

#[allow(clippy::needless_pass_by_value)]
fn store(err: flow_edit::FlowEditError) -> CoreError {
    CoreError::Store {
        reason: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{
        BarrierStack, UnlockPath, UnlockRoute, WaitPath, unlock_path,
    };
    use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
    use lockin_proto::detect::v1::{Category, CategorySet};
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{Profile, SelectMode};

    use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_commitment};

    mod browser {
        include!("edit_browser_tests.rs");
    }

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("lockin-edit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        path.to_str().expect("utf8").to_owned()
    }

    fn app(key: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: key.into(),
            ..SelectorRef::default()
        }
    }

    fn flow() -> Flow {
        Flow {
            id: "rule-1".into(),
            title: "Old".into(),
            enabled: true,
            select_mode: SelectMode::Listed.into(),
            selects: vec![app("a"), app("b")],
            ..Flow::default()
        }
    }

    fn seed(path: &str, active: &str, flow: &Flow, wait_minutes: i32) {
        let mut commitment = device_commitment();
        commitment.active_level_id = active.to_owned();
        if wait_minutes > 0
            && let Some(level) = commitment
                .levels
                .iter_mut()
                .find(|level| level.id == active)
        {
            level.unlock = Some(BarrierStack {
                routes: vec![UnlockRoute {
                    id: "wait".into(),
                    steps: vec![UnlockPath {
                        id: "wait".into(),
                        kind: Some(unlock_path::Kind::Wait(WaitPath {
                            minutes: wait_minutes,
                        })),
                    }],
                }],
                ..BarrierStack::default()
            });
        }
        let bundle = PolicyBundle {
            flows: vec![flow.clone()],
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(path), &bundle.encode_to_vec()).expect("bundle");
    }

    fn finish(path: &str, id: &str, now: i64, route: &str) -> EditOutcome {
        complete_edit(
            path.to_owned(),
            id.to_owned(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            now,
            String::new(),
            0,
            route.to_owned(),
            String::new(),
        )
        .expect("complete")
    }

    #[test]
    fn rank_off_stores_the_disable() {
        let path = dir("off");
        let mut proposed = flow();
        seed(&path, OFF_LEVEL_ID, &proposed, 0);
        proposed.enabled = false;
        proposed.title = "New".into();
        let outcome =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 1).expect("save");
        assert_eq!(outcome.challenge_id, "");
        let bundle = PolicyBundle::decode(outcome.bundle.as_slice()).expect("bundle");
        let saved = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("flow");
        assert!(!saved.enabled);
        assert_eq!(saved.title, "New");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn adding_an_open_app_waits_and_removing_one_writes_now() {
        let path = dir("open-app");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let mut bundle = read_bundle(Path::new(&path)).expect("bundle");
        bundle.apps = Some(AppsConfig {
            user_open_app_ids: vec!["com.instagram.android".into()],
            pinned_open_app_ids: vec!["com.instagram.android".into(), "dev.lockin.v2".into()],
            ..AppsConfig::default()
        });
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("write");

        let removed = commit_open_app(
            path.clone(),
            "com.instagram.android".into(),
            "Instagram".into(),
            false,
            false,
            5,
        )
        .expect("remove");
        assert_eq!(removed.challenge_id, "");
        let bundle = PolicyBundle::decode(removed.bundle.as_slice()).expect("bundle");
        let apps = bundle.apps.as_ref().expect("apps");
        assert_eq!(apps.user_open_app_ids, Vec::<String>::new());
        assert!(
            !apps
                .pinned_open_app_ids
                .iter()
                .any(|id| id == "com.instagram.android")
        );
        assert!(
            apps.pinned_open_app_ids
                .iter()
                .any(|id| id == "dev.lockin.v2")
        );

        let queued = commit_open_app(
            path.clone(),
            "com.instagram.android".into(),
            "Instagram".into(),
            true,
            false,
            6,
        )
        .expect("add");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.sentence, "Leave Instagram open.");
        let waiting = PolicyBundle::decode(queued.bundle.as_slice()).expect("bundle");
        assert_eq!(
            waiting.apps.expect("apps").user_open_app_ids,
            Vec::<String>::new()
        );

        let required = commit_open_app(
            path.clone(),
            "dev.lockin.v2".into(),
            "Lock-In".into(),
            false,
            false,
            7,
        );
        assert!(required.is_err());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn complete_edit_leaves_the_active_level() {
        let path = dir("level");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 0);
        let mut proposed = current.clone();
        proposed.enabled = false;
        proposed.title = "New".into();
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 10).expect("queue");
        assert_eq!(queued.kind, "LOOSEN");
        let bundle = PolicyBundle::decode(queued.bundle.as_slice()).expect("bundle");
        assert_eq!(
            bundle
                .commitment
                .as_ref()
                .expect("commitment")
                .active_level_id,
            DEMO_LEVEL_ID
        );
        let saved = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("flow");
        assert!(saved.enabled);
        assert_eq!(saved.title, "New");

        let done = finish(&path, &queued.challenge_id, 11, "");
        assert_eq!(done.challenge_id, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("bundle");
        assert_eq!(
            bundle
                .commitment
                .as_ref()
                .expect("commitment")
                .active_level_id,
            DEMO_LEVEL_ID
        );
        let saved = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("flow");
        assert!(!saved.enabled);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_passed_profile_challenge_writes_the_queued_field() {
        let path = dir("profile-pass");
        let mut commitment = device_commitment();
        commitment.active_level_id = DEMO_LEVEL_ID.to_owned();
        let current = Profile {
            id: "focus".into(),
            title: "Focus".into(),
            enabled: true,
            ..Profile::default()
        };
        let bundle = PolicyBundle {
            commitment: Some(commitment),
            profiles: vec![current],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        let proposed = Profile {
            id: "focus".into(),
            title: "Deep".into(),
            enabled: false,
            active: vec![WeeklyWindow {
                days: vec![DayOfWeek::Monday.into()],
                start_minute: 9 * 60,
                end_minute: 12 * 60,
                all_day: false,
            }],
            auto_off_at_unix_ms: 50,
            ..Profile::default()
        };
        let refused =
            crate::bundle_edit::apply_profile(path.clone(), proposed.encode_to_vec(), false);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        let id = reason.split('\n').nth(1).expect("id").to_owned();
        let held = PolicyBundle::decode(
            flow_edit::read_bundle(Path::new(&path))
                .expect("read")
                .as_slice(),
        )
        .expect("held");
        let held_profile = &held.profiles[0];
        assert!(held_profile.enabled);
        assert_eq!(held_profile.active, Vec::new());
        assert_eq!(held_profile.auto_off_at_unix_ms, 0);
        assert_eq!(held_profile.title, "Deep");

        let done = finish(&path, &id, 11, "");
        assert_eq!(done.challenge_id, "");
        let saved = PolicyBundle::decode(done.bundle.as_slice()).expect("saved");
        let profile = &saved.profiles[0];
        assert!(!profile.enabled);
        assert_eq!(profile.active[0].end_minute, 12 * 60);
        assert_eq!(profile.auto_off_at_unix_ms, 50);
        assert_eq!(profile.title, "Deep");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_multi_field_save_needs_one_challenge() {
        let path = dir("two");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 5);
        let mut proposed = current.clone();
        proposed.selects.clear();
        proposed.enabled = false;
        proposed.title = "Evening Prayers".into();
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 20).expect("queue");
        assert_ne!(queued.challenge_id, "");
        assert!(queued.sentence.contains("Stop blocking a."));
        assert!(queued.sentence.contains("Stop blocking b."));
        assert!(queued.sentence.contains("Turn this rule off."));
        assert_eq!(load_pending(Path::new(&path)).edits.len(), 1);
        let held = PolicyBundle::decode(queued.bundle.as_slice()).expect("held bundle");
        assert_eq!(held.flows[0].selects, current.selects);
        assert!(held.flows[0].enabled);
        assert_eq!(held.flows[0].title, proposed.title);
        let waiting = finish(&path, &queued.challenge_id, 21, "wait");
        assert_eq!(waiting.challenge_id, queued.challenge_id);
        assert_eq!(waiting.wait_minutes, 5);
        assert_eq!(waiting.bundle, queued.bundle);
        let done = finish(&path, &queued.challenge_id, 21 + 5 * 60_000, "wait");
        assert_eq!(done.challenge_id, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("bundle");
        let saved = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("flow");
        assert_eq!(saved, &proposed);
        assert_eq!(
            bundle.commitment.expect("commitment").active_level_id,
            DEMO_LEVEL_ID
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn cancelling_a_rule_challenge_drops_all_held_fields() {
        let path = dir("cancel-batch");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 0);
        let mut proposed = current.clone();
        proposed.selects.pop();
        proposed.enabled = false;
        proposed.title = "Renamed".into();
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 20).expect("queue");
        let cancelled = cancel_pending_edit(path.clone(), queued.challenge_id).expect("cancel");
        assert_eq!(cancelled.challenge_id.len(), 0);
        assert_eq!(load_pending(Path::new(&path)).edits.len(), 0);
        let bundle = PolicyBundle::decode(cancelled.bundle.as_slice()).expect("bundle");
        assert!(bundle.flows[0].enabled);
        assert_eq!(bundle.flows[0].selects, current.selects);
        assert_eq!(bundle.flows[0].title, proposed.title);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn screen_threshold_resets_use_inherited_defaults_and_keep_tighter_edits_on_cancel() {
        let path = dir("screen-threshold-reset");
        let directory = Path::new(&path);
        let mut current = flow();
        current.screen_watch = true;
        current.falcons_line = Some(0.6);
        current.five_class_line = Some(0.7);
        seed(&path, DEMO_LEVEL_ID, &current, 0);
        let mut bundle = read_bundle(directory).expect("bundle");
        bundle.categories = Some(CategorySet {
            categories: vec![
                Category {
                    id: "adult".into(),
                    threshold: 0.82,
                    ..Category::default()
                },
                Category {
                    id: "five".into(),
                    threshold: 0.55,
                    ..Category::default()
                },
            ],
            ..CategorySet::default()
        });
        flow_edit::write_bundle(directory, &bundle.encode_to_vec()).expect("seed categories");

        let mut proposed = current.clone();
        proposed.falcons_line = None;
        proposed.five_class_line = None;
        proposed.title = "Renamed".into();

        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 20).expect("queue");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.sentence, "Reset the image line to default.");
        let pending = load_pending(directory);
        let op = pending.edits[0].op.as_ref().expect("op");
        assert_eq!(op.field_path, "falcons_line");
        assert_eq!(pending.edits[0].extra_ops.len(), 0);

        cancel_pending_edit(path.clone(), queued.challenge_id).expect("cancel");
        assert_eq!(load_pending(directory).edits.len(), 0);
        let cancelled = read_bundle(directory).expect("cancelled bundle");
        let saved = &cancelled.flows[0];
        assert_eq!(saved.falcons_line, current.falcons_line);
        assert!(saved.five_class_line.is_none());
        assert_eq!(saved.title, proposed.title);

        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 21).expect("queue");
        assert!(!queued.challenge_id.is_empty());
        let done = finish(&path, &queued.challenge_id, 22, "");
        assert_eq!(done.challenge_id, "");
        assert_eq!(
            read_bundle(directory).expect("completed bundle").flows[0],
            proposed
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn changed_screen_thresholds_are_validated_without_rejecting_legacy_values() {
        let path = dir("screen-threshold-validation");
        let directory = Path::new(&path);
        let mut current = flow();
        current.falcons_line = Some(f32::NAN);
        seed(&path, OFF_LEVEL_ID, &current, 0);
        let before = read_bundle_bytes(directory).expect("before");

        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.01] {
            let mut proposed = current.clone();
            proposed.five_class_line = Some(invalid);
            let error = commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 20)
                .expect_err("invalid line");
            assert!(
                error
                    .to_string()
                    .contains("invalid_vision_threshold:five_class_line")
            );
            assert_eq!(read_bundle_bytes(directory).expect("unchanged"), before);
            assert_eq!(load_pending(directory).edits.len(), 0);
        }

        current.title = "Renamed".into();
        current.five_class_line = Some(1.0);
        commit_flow_edit(path.clone(), current.encode_to_vec(), false, 21).expect("valid edit");
        let bundle = read_bundle(directory).expect("saved");
        assert_eq!(bundle.flows[0].title, "Renamed");
        assert!(bundle.flows[0].falcons_line.expect("legacy score").is_nan());
        assert_eq!(bundle.flows[0].five_class_line, Some(1.0));

        current.falcons_line = Some(0.0);
        commit_flow_edit(path.clone(), current.encode_to_vec(), false, 22).expect("repair");
        let bundle = read_bundle(directory).expect("saved repair");
        assert_eq!(bundle.flows[0], current);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn invalid_pending_screen_threshold_refuses_the_whole_policy_batch() {
        let path = dir("screen-threshold-queued-validation");
        let directory = Path::new(&path);
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let before = read_bundle_bytes(directory).expect("before");
        let op = EditOp {
            entity: "flow".into(),
            entity_id: "rule-1".into(),
            field_path: "enabled".into(),
            body: Some(edit_op::Body::SetBool(false)),
        };
        for invalid in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.5,
            f64::from_bits(1.0_f64.to_bits() + 1),
        ] {
            let edit = PendingEdit {
                op: Some(op.clone()),
                extra_ops: vec![EditOp {
                    field_path: "falcons_line".into(),
                    body: Some(edit_op::Body::SetOptionalDouble(invalid)),
                    ..op.clone()
                }],
                ..PendingEdit::default()
            };
            let error = apply_queued(&path, &edit).expect_err("invalid queued line");
            assert!(
                error
                    .to_string()
                    .contains("invalid_vision_threshold:falcons_line")
            );
            assert_eq!(read_bundle_bytes(directory).expect("unchanged"), before);
        }
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_second_save_does_not_join_the_queue() {
        let path = dir("busy");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 0);
        let mut proposed = current.clone();
        proposed.enabled = false;
        commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 30).expect("queue");
        let mut again = current.clone();
        again.falcons_line = Some(0.9);
        let err =
            commit_flow_edit(path.clone(), again.encode_to_vec(), false, 31).expect_err("refused");
        assert!(err.to_string().contains("edit_pending"));
        let bundle = PolicyBundle::decode(
            read_bundle_bytes(Path::new(&path))
                .expect("read")
                .as_slice(),
        )
        .expect("bundle");
        let saved = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("flow");
        assert!(saved.falcons_line.is_none());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_route_wait_does_not_apply_until_it_is_over() {
        let path = dir("wait");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 5);
        let mut proposed = current.clone();
        proposed.enabled = false;
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 40).expect("queue");
        let waiting = finish(&path, &queued.challenge_id, 41, "wait");
        assert_eq!(waiting.challenge_id, queued.challenge_id);
        assert_eq!(waiting.wait_minutes, 5);
        let bundle = PolicyBundle::decode(waiting.bundle.as_slice()).expect("bundle");
        assert!(
            bundle
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1" && flow.enabled)
        );
        let done = finish(&path, &queued.challenge_id, 41 + 5 * 60_000, "wait");
        assert_eq!(done.challenge_id, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("bundle");
        assert!(
            bundle
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1" && !flow.enabled)
        );
        assert_eq!(
            bundle.commitment.expect("commitment").active_level_id,
            DEMO_LEVEL_ID
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn level_lower_delay_wait_applies_to_rule_edits_without_route_wait() {
        let path = dir("level-delay-wait");
        let current = flow();
        let mut commitment = device_commitment();
        commitment.active_level_id = DEMO_LEVEL_ID.to_owned();
        if let Some(level) = commitment
            .levels
            .iter_mut()
            .find(|level| level.id == DEMO_LEVEL_ID)
        {
            level.lower_delay_minutes = 60;
            level.unlock = Some(BarrierStack::default());
        }
        let bundle = PolicyBundle {
            flows: vec![current.clone()],
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("bundle");

        let mut proposed = current.clone();
        proposed.enabled = false;
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 40).expect("queue");
        let waiting = finish(&path, &queued.challenge_id, 41, "");
        assert_eq!(waiting.challenge_id, queued.challenge_id);
        assert_eq!(waiting.wait_minutes, 60);
        let bundle = PolicyBundle::decode(waiting.bundle.as_slice()).expect("bundle");
        assert!(
            bundle
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1" && flow.enabled)
        );
        let done = finish(&path, &queued.challenge_id, 41 + 60 * 60_000, "");
        assert_eq!(done.challenge_id, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("bundle");
        assert!(
            bundle
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1" && !flow.enabled)
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn restore_bundle_writes_while_locked() {
        let path = dir("restore");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let remote = PolicyBundle {
            flows: vec![Flow {
                id: "from-server".into(),
                enabled: true,
                title: "Restored".into(),
                ..Flow::default()
            }],
            commitment: Some(device_commitment()),
            ..PolicyBundle::default()
        };
        let saved = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 50).expect("save");
        assert_eq!(saved.challenge_id, "");
        let bundle = PolicyBundle::decode(saved.bundle.as_slice()).expect("bundle");
        assert_eq!(bundle.flows.len(), 1);
        assert_eq!(bundle.flows[0].id, "from-server");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_locked_sync_writes_a_rule_off() {
        let path = dir("locked-diff");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let mut remote = read_bundle(Path::new(&path)).expect("current");
        remote.flows[0].enabled = false;
        remote.flows[0].title = "Renamed".into();
        remote.flows.push(Flow {
            id: "added".into(),
            enabled: true,
            title: "Added".into(),
            ..Flow::default()
        });
        let saved = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 70).expect("save");
        assert_eq!(saved.challenge_id, "");
        let bundle = PolicyBundle::decode(saved.bundle.as_slice()).expect("bundle");
        let kept = bundle
            .flows
            .iter()
            .find(|flow| flow.id == "rule-1")
            .expect("rule");
        assert!(!kept.enabled);
        assert_eq!(kept.title, "Renamed");
        assert!(bundle.flows.iter().any(|flow| flow.id == "added"));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_local_challenge_keeps_that_rule_across_a_sync() {
        let path = dir("local-pending-sync");
        let current = flow();
        seed(&path, DEMO_LEVEL_ID, &current, 0);
        let mut proposed = current.clone();
        proposed.enabled = false;
        let queued =
            commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 20).expect("queue");
        assert_ne!(queued.challenge_id, "");
        let mut remote = read_bundle(Path::new(&path)).expect("current");
        remote.flows[0].title = "From sync".into();
        remote.flows[0].enabled = false;
        let saved = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 70).expect("save");
        assert_eq!(saved.challenge_id, "");
        assert_eq!(
            load_pending(Path::new(&path)).edits[0].id,
            queued.challenge_id
        );
        let bundle = PolicyBundle::decode(saved.bundle.as_slice()).expect("bundle");
        assert!(bundle.flows[0].enabled);
        assert_eq!(bundle.flows[0].title, current.title);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_stuck_bundle_restore_does_not_block_the_next_sync() {
        let path = dir("drop-restore");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let dir_path = Path::new(&path);
        let mut queue = PendingEdits {
            edits: vec![PendingEdit {
                id: "edit-old".into(),
                sentence: "Restore rules from the server.".into(),
                kind: PendingKind::Loosen.into(),
                op: Some(EditOp {
                    entity: "bundle".into(),
                    entity_id: "bundle".into(),
                    field_path: "bundle".into(),
                    body: Some(edit_op::Body::Replace(vec![1, 2, 3])),
                    ..EditOp::default()
                }),
                ..PendingEdit::default()
            }],
        };
        std::fs::write(dir_path.join(PENDING_NAME), queue.encode_to_vec()).expect("queue file");
        let mut remote = read_bundle(dir_path).expect("current");
        remote.flows.push(Flow {
            id: "added".into(),
            enabled: true,
            ..Flow::default()
        });
        let saved = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 80).expect("save");
        assert_eq!(saved.challenge_id.len(), 0);
        let bundle = PolicyBundle::decode(saved.bundle.as_slice()).expect("bundle");
        assert!(bundle.flows.iter().any(|flow| flow.id == "added"));
        queue = load_pending(dir_path);
        assert_eq!(queue.edits.len(), 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn restore_bundle_writes_now_when_off() {
        let path = dir("restore-off");
        seed(&path, OFF_LEVEL_ID, &flow(), 0);
        let remote = PolicyBundle {
            flows: vec![Flow {
                id: "from-server".into(),
                enabled: true,
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        let done = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 60).expect("write");
        assert_eq!(done.challenge_id, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("bundle");
        assert_eq!(bundle.flows.len(), 1);
        assert_eq!(bundle.flows[0].id, "from-server");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_shorter_night_waits_and_the_lock_stays() {
        let path = dir("night");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let current = NightPlan {
            id: "sleep".into(),
            enabled: true,
            lights_out_minute: 23 * 60,
            wake_minute: 7 * 60,
            ..NightPlan::default()
        };
        crate::bundle_store::apply_night_plan(path.clone(), current.encode_to_vec())
            .expect("seed night");
        let mut shorter = current.clone();
        shorter.wake_minute = 6 * 60;
        let queued = commit_night_plan(path.clone(), shorter.encode_to_vec(), 10).expect("queue");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.sentence, "Shorten the night.");
        let bundle = PolicyBundle::decode(queued.bundle.as_slice()).expect("bundle");
        let saved = bundle
            .night_plans
            .iter()
            .find(|plan| plan.id == "sleep")
            .expect("night");
        assert_eq!(saved.wake_minute, 7 * 60);
        let done = finish(&path, &queued.challenge_id, 11, "");
        let bundle = PolicyBundle::decode(done.bundle.as_slice()).expect("done");
        assert_eq!(
            bundle.commitment.expect("commitment").active_level_id,
            DEMO_LEVEL_ID
        );
        let saved = bundle
            .night_plans
            .iter()
            .find(|plan| plan.id == "sleep")
            .expect("night");
        assert_eq!(saved.wake_minute, 6 * 60);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_queued_web_edit_clears_require_extension() {
        let path = dir("web-off");
        let bundle = PolicyBundle {
            web: Some(lockin_proto::builtin::v1::WebConfig {
                require_extension: true,
                read_webview_urls: true,
                ..lockin_proto::builtin::v1::WebConfig::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        let edit = PendingEdit {
            op: Some(lockin_policy::pending_require_extension_off().op),
            ..PendingEdit::default()
        };
        let bytes = apply_queued(&path, &edit).expect("apply");
        let saved = PolicyBundle::decode(bytes.as_slice()).expect("bundle");
        let web = saved.web.expect("web");
        assert!(!web.require_extension);
        assert!(web.read_webview_urls);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_new_writer_has_to_be_classified_or_listed() {
        let guarded = [
            "commit_restore_bundle",
            "commit_flow_edit",
            "commit_night_plan",
            "commit_alarm_plans",
            "commit_linux_protections",
            "commit_mac_protections",
            "apply_hold_installs",
            "apply_protect_app_overwrite",
            "remove_extension",
            "forget_unsupported_browser",
            "begin_upstream_edit",
            "begin_vpn_stop_edit",
            "begin_buddy_unlink",
            "begin_buddy_browsing_off",
            "begin_vpn_force_slot_off",
            "commit_allowed_hosts",
            "commit_block_releases",
            "apply_block_browser_vpn_extensions",
        ];
        let allowed = [
            "apply_app_classification",
            "commit_qr_key",
            "commit_nfc_key",
            "apply_extension_config",
            "apply_flow_edit",
            "apply_signal_changed",
            "apply_profile",
            "apply_settings",
            "apply_web_config",
            "apply_night_plan",
            "apply_alarm_plans",
            "apply_emergency",
            "apply_night_runtime",
            "apply_event",
            "commit_open_app",
            // Writes only the private sound store, never the policy bundle.
            "remove_alarm_sound",
            // The wait was already accepted when the schedule was stored.
            "apply_scheduled_protection",
            // Re-arms only tighten enabled/protection flags when their timer expires.
            "apply_due_rearms",
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&root).expect("src") {
            let entry = entry.expect("entry");
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.ends_with(".rs") {
                continue;
            }
            let text = std::fs::read_to_string(entry.path()).expect("read");
            for line in text.lines() {
                let Some(rest) = line.trim().strip_prefix("pub fn ") else {
                    continue;
                };
                let Some(fn_name) = rest.split('(').next() else {
                    continue;
                };
                let writer = fn_name.starts_with("apply_")
                    || fn_name.starts_with("remove_")
                    || fn_name.starts_with("forget_")
                    || fn_name.starts_with("commit_")
                    || fn_name.starts_with("begin_");
                if writer {
                    found.push(fn_name.to_owned());
                }
            }
        }
        for name in &found {
            assert!(
                guarded.contains(&name.as_str()) || allowed.contains(&name.as_str()),
                "{name} writes without a classify path or an allow entry"
            );
        }
        for name in guarded {
            assert!(
                found.iter().any(|item| item == name),
                "{name} is not a writer"
            );
        }
    }

    #[test]
    fn a_title_save_keeps_the_stored_runtime() {
        let path = dir("title-runtime");
        let stored = flow();
        let bundle = PolicyBundle {
            revision: 3,
            flows: vec![stored.clone()],
            ..PolicyBundle::default()
        };
        let attempt = lockin_proto::policy::v1::FlowAttempts {
            flow_id: stored.id.clone(),
            count: 2,
            window_started_unix_ms: 1_700_000_000_000,
        };
        let runtime = lockin_proto::sync::v1::RuntimeState {
            state_revision: 7,
            attempts: vec![attempt.clone()],
            ..lockin_proto::sync::v1::RuntimeState::default()
        };
        let seeded = lockin_proto::sync::v1::PolicyStore {
            bundle_wire: bundle.encode_to_vec(),
            runtime: Some(runtime),
        };
        crate::policy_store::commit(Path::new(&path), 0, 0, &seeded.encode_to_vec()).expect("seed");

        let store_path = Path::new(&path).join("policy_store.pb");
        let before = std::fs::read(&store_path).expect("stored");
        let open = lockin_proto::sync::v1::PolicyStore::decode(before.as_slice()).expect("store");
        let open_runtime = open.runtime.expect("runtime");
        assert_eq!(open_runtime.state_revision, 7);
        assert_eq!(open_runtime.attempts, vec![attempt.clone()]);
        assert_eq!(open_runtime.lockouts.len(), 0);

        let mut renamed = stored;
        renamed.title = "Renamed".into();
        let saved =
            commit_flow_edit(path.clone(), renamed.encode_to_vec(), false, 0).expect("save");
        let returned = PolicyBundle::decode(saved.bundle.as_slice()).expect("returned");
        assert_eq!(returned.flows[0].title, "Renamed");

        let after = std::fs::read(&store_path).expect("reloaded");
        let reloaded =
            lockin_proto::sync::v1::PolicyStore::decode(after.as_slice()).expect("reloaded");
        let reloaded_bundle =
            PolicyBundle::decode(reloaded.bundle_wire.as_slice()).expect("bundle");
        assert_eq!(reloaded_bundle.flows[0].title, "Renamed");
        assert_eq!(reloaded_bundle.flows[0].id, "rule-1");
        let kept = reloaded.runtime.expect("runtime");
        assert_eq!(kept.state_revision, 7);
        assert_eq!(kept.attempts, vec![attempt]);
        assert_eq!(kept.lockouts.len(), 0);

        let mut names: Vec<String> = std::fs::read_dir(&path)
            .expect("dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| !name.ends_with(".tmp"))
            .collect();
        names.sort();
        let stores: Vec<_> = names
            .iter()
            .filter(|name| name.contains("store"))
            .cloned()
            .collect();
        assert_eq!(stores, vec!["policy_store.pb".to_owned()]);
        assert!(!Path::new(&path).join(flow_edit::BUNDLE_NAME).exists());

        let dropped = lockin_proto::sync::v1::PolicyStore {
            bundle_wire: PolicyBundle {
                revision: 3,
                flows: vec![flow()],
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
            runtime: Some(lockin_proto::sync::v1::RuntimeState {
                state_revision: 99,
                ..lockin_proto::sync::v1::RuntimeState::default()
            }),
        };
        assert_eq!(
            crate::policy_store::commit(Path::new(&path), 3, 7, &dropped.encode_to_vec())
                .unwrap_err(),
            crate::policy_store::CommitError::Stale
        );
        assert_eq!(std::fs::read(&store_path).expect("kept"), after);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn begin_vpn_stop_edit_queues_when_active_and_arms_one_shot_pass() {
        let off_path = dir("vpn_stop_off");
        seed(&off_path, "", &flow(), 0);
        let off = begin_vpn_stop_edit(off_path.clone(), 10).expect("off");
        assert_eq!(off.challenge_id.len(), 0);
        let _ = std::fs::remove_dir_all(&off_path);

        let on_path = dir("vpn_stop_on");
        seed(&on_path, DEMO_LEVEL_ID, &flow(), 0);
        let queued = begin_vpn_stop_edit(on_path.clone(), 10).expect("queued");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.entity, "vpn_stop");
        assert!(!queued.challenge_id.is_empty());

        let done = finish(&on_path, &queued.challenge_id, 11, "");
        assert_eq!(done.challenge_id, "");
        assert!(crate::net::consume_vpn_stop_pass());
        assert!(!crate::net::consume_vpn_stop_pass());
        let _ = std::fs::remove_dir_all(&on_path);
    }

    #[test]
    fn begin_vpn_force_slot_off_queues_when_active_and_arms_one_shot_pass() {
        let off_path = dir("vpn_force_slot_off");
        seed(&off_path, "", &flow(), 0);
        let off = begin_vpn_force_slot_off(off_path.clone(), 10).expect("off");
        assert_eq!(off.challenge_id.len(), 0);
        let _ = std::fs::remove_dir_all(&off_path);

        let on_path = dir("vpn_force_slot_on");
        seed(&on_path, DEMO_LEVEL_ID, &flow(), 0);
        let queued = begin_vpn_force_slot_off(on_path.clone(), 10).expect("queued");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.entity, "vpn_force_slot");
        assert!(!queued.challenge_id.is_empty());

        let done = finish(&on_path, &queued.challenge_id, 11, "");
        assert_eq!(done.challenge_id, "");
        assert!(crate::net::consume_vpn_force_slot_pass());
        assert!(!crate::net::consume_vpn_force_slot_pass());
        let _ = std::fs::remove_dir_all(&on_path);
    }

    #[test]
    fn begin_buddy_browsing_off_queues_when_active_and_clears_on_complete() {
        let off_path = dir("buddy_browsing_off");
        seed(&off_path, "", &flow(), 0);
        let off = begin_buddy_browsing_off(off_path.clone(), 10).expect("off");
        assert_eq!(off.challenge_id.len(), 0);
        let _ = std::fs::remove_dir_all(&off_path);

        let on_path = dir("buddy_browsing_on");
        seed(&on_path, DEMO_LEVEL_ID, &flow(), 0);
        let queued = begin_buddy_browsing_off(on_path.clone(), 10).expect("queued");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.entity, "buddy");
        assert_eq!(
            queued.sentence,
            "Turn off buddy browsing and search visibility."
        );
        assert!(!queued.challenge_id.is_empty());

        let done = finish(&on_path, &queued.challenge_id, 11, "");
        assert_eq!(done.challenge_id.len(), 0);
        let _ = std::fs::remove_dir_all(&on_path);
    }

    #[test]
    fn commit_allowed_hosts_gates_batch_add_and_revokes_immediately() {
        let off_path = dir("allowed_hosts_off");
        seed(&off_path, "", &flow(), 0);
        let add_batch = NetworkPolicy {
            allowed_hosts: vec![
                AllowedHost {
                    host: "Gateway.Discord.gg.".to_owned(),
                    app_id: "com.discord".to_owned(),
                },
                AllowedHost {
                    host: "cdn.example.com".to_owned(),
                    app_id: String::new(),
                },
            ],
            ..NetworkPolicy::default()
        }
        .encode_to_vec();
        let off = commit_allowed_hosts(off_path.clone(), add_batch.clone(), vec![], 10)
            .expect("ungated add");
        assert_eq!(off.challenge_id.len(), 0);
        let saved = PolicyBundle::decode(off.bundle.as_slice()).unwrap();
        let hosts = &saved.network.unwrap().allowed_hosts;
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].host, "cdn.example.com");
        assert_eq!(hosts[0].app_id, "");
        assert_eq!(hosts[1].host, "gateway.discord.gg");
        assert_eq!(hosts[1].app_id, "com.discord");
        let _ = std::fs::remove_dir_all(&off_path);

        let on_path = dir("allowed_hosts_on");
        seed(&on_path, DEMO_LEVEL_ID, &flow(), 0);
        let queued =
            commit_allowed_hosts(on_path.clone(), add_batch, vec![], 10).expect("gated batch");
        assert_eq!(queued.kind, "LOOSEN");
        assert_eq!(queued.entity, "network_allow");
        assert!(!queued.challenge_id.is_empty());

        let before = PolicyBundle::decode(queued.bundle.as_slice()).unwrap();
        assert!(
            before
                .network
                .as_ref()
                .is_none_or(|n| n.allowed_hosts.is_empty())
        );

        let done = finish(&on_path, &queued.challenge_id, 11, "");
        assert_eq!(done.challenge_id.len(), 0);
        let after = PolicyBundle::decode(done.bundle.as_slice()).unwrap();
        assert_eq!(after.network.unwrap().allowed_hosts.len(), 2);

        let revoke = NetworkPolicy {
            allowed_hosts: vec![AllowedHost {
                host: "gateway.discord.gg".to_owned(),
                app_id: "com.discord".to_owned(),
            }],
            ..NetworkPolicy::default()
        }
        .encode_to_vec();
        let tightened = commit_allowed_hosts(on_path.clone(), vec![], revoke, 12).expect("revoke");
        assert_eq!(tightened.challenge_id.len(), 0);
        let after_revoke = PolicyBundle::decode(tightened.bundle.as_slice()).unwrap();
        assert_eq!(after_revoke.network.unwrap().allowed_hosts.len(), 1);
        let _ = std::fs::remove_dir_all(&on_path);
    }

    #[test]
    fn sync_hold_and_missing_flow_pending_edits_do_not_block_toggles() {
        let path = dir("prune-pending");
        seed(&path, DEMO_LEVEL_ID, &flow(), 0);
        let dir_path = Path::new(&path);
        let sync_queue = PendingEdits {
            edits: vec![
                PendingEdit {
                    id: "sync-10-0".into(),
                    sentence: "Turn protection off.".into(),
                    kind: PendingKind::Loosen.into(),
                    op: Some(EditOp {
                        entity: "active-level".into(),
                        entity_id: "active-level".into(),
                        ..EditOp::default()
                    }),
                    ..PendingEdit::default()
                },
                PendingEdit {
                    id: "edit-9-0".into(),
                    sentence: "Turn off deleted rule.".into(),
                    kind: PendingKind::Loosen.into(),
                    op: Some(EditOp {
                        entity: "flow".into(),
                        entity_id: "deleted-flow".into(),
                        ..EditOp::default()
                    }),
                    ..PendingEdit::default()
                },
            ],
        };
        save_pending(dir_path, &sync_queue).expect("save pending");

        let mut proposed = flow();
        proposed.enabled = false;
        let queued = commit_flow_edit(path.clone(), proposed.encode_to_vec(), false, 100)
            .expect("should not block on stale sync/missing-flow edits");
        assert!(!queued.challenge_id.is_empty());
        assert_eq!(queued.entity_id, "rule-1");
        let _ = std::fs::remove_dir_all(&path);
    }
}
