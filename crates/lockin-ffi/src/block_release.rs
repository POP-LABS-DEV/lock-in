//! Per-target releases from Active blocks.
//!
//! The grants live in `policy_block_releases.pb`. Device Protection queues one
//! loosen challenge for the whole selection. Protection off writes immediately.

use std::path::Path;

use prost::Message;

use lockin_policy::PendingDraft;
use lockin_proto::commitment::v1::{BlockRelease, BlockReleaseBatch, EditOp, PendingKind, edit_op};
use lockin_proto::sync::v1::{PolicyBundle, SyncedRuntimeState};

use crate::edit::{EditOutcome, enqueue, has_blocking_pending, outcome, read_bundle_bytes};
use crate::{CoreError, decode_error, protection};

pub const RUNTIME_NAME: &str = "policy_block_releases.pb";

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 1_440;

#[path = "block_release_store.rs"]
mod store;

/// Lists what the bundle is blocking for this context.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when either payload is not the expected message.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn active_blocks(bundle: Vec<u8>, context: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let context = lockin_proto::policy::v1::EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    Ok(lockin_policy::active_blocks(&bundle, &context).encode_to_vec())
}

/// Writes the selected releases, or queues one challenge when protection is on.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `batch` is not a [`BlockReleaseBatch`].
/// Returns [`CoreError::Transition`] with `edit_pending` when another challenge is queued.
/// Returns [`CoreError::Store`] when a file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_block_releases(
    files_dir: String,
    batch: Vec<u8>,
    now_unix_ms: i64,
    utc_offset_minutes: i64,
) -> Result<EditOutcome, CoreError> {
    let parsed = decode_batch(&batch)?;
    let dir = Path::new(&files_dir);
    let bundle = read_bundle_bytes(dir)?;
    let releases = open_releases(parsed.releases, now_unix_ms);
    if releases.is_empty() {
        return Ok(outcome(bundle, None, 0));
    }
    let stored = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    if releases
        .iter()
        .any(|release| is_guard_flow_id(&stored, &release.flow_id))
    {
        return Err(protection::refused("guard_flow"));
    }
    let gated = crate::flows::protection_active(stored.commitment.as_ref());
    if gated && has_blocking_pending(dir, Some(&stored)) {
        return Err(protection::refused("edit_pending"));
    }
    if gated {
        let offset = i32::try_from(utc_offset_minutes).unwrap_or(0);
        let queued = enqueue(dir, vec![draft(&releases, offset)], now_unix_ms)?;
        return Ok(outcome(bundle, queued.as_ref(), 0));
    }
    store::write_releases(dir, &releases, now_unix_ms)?;
    Ok(outcome(bundle, None, 0))
}

/// Encoded [`Grant`]s that are still open.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the runtime file cannot be read as a directory path.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn block_release_grants(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<Vec<Vec<u8>>, CoreError> {
    Ok(store::open_grant_bytes(Path::new(&files_dir), now_unix_ms))
}

/// Deletes these releases immediately. Turning a block back on does not check protection.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn revoke_block_releases(
    files_dir: String,
    grant_ids: Vec<String>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    store::revoke(Path::new(&files_dir), &grant_ids, now_unix_ms)
}

/// Grant ids this device turned back on that are still inside their old window.
///
/// # Errors
///
/// A missing file is an empty list. This does not fail.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn block_release_revoked_ids(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<Vec<String>, CoreError> {
    Ok(store::revoked_ids(Path::new(&files_dir), now_unix_ms))
}

/// Copies block-release grants from a synced runtime into the local file.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `runtime_state` is not a [`SyncedRuntimeState`].
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn adopt_block_releases(
    files_dir: String,
    runtime_state: Vec<u8>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let state = SyncedRuntimeState::decode(runtime_state.as_slice())
        .map_err(|error| decode_error("SyncedRuntimeState", &error))?;
    store::adopt(Path::new(&files_dir), &state, now_unix_ms)
}

/// Writes the grants stored on a passed challenge.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the stored payload is not a batch.
/// Returns [`CoreError::Store`] when the file cannot be written.
pub(crate) fn apply_queued_release(
    files_dir: &str,
    op: &EditOp,
    requested_at_unix_ms: i64,
) -> Result<(), CoreError> {
    let Some(edit_op::Body::Replace(payload)) = op.body.as_ref() else {
        return Ok(());
    };
    let batch = decode_batch(payload)?;
    let dir = Path::new(files_dir);
    let stored = read_bundle_bytes(dir)
        .ok()
        .and_then(|bytes| PolicyBundle::decode(bytes.as_slice()).ok());
    let releases: Vec<BlockRelease> = open_releases(batch.releases, requested_at_unix_ms)
        .into_iter()
        .filter(|release| {
            stored
                .as_ref()
                .is_none_or(|bundle| !is_guard_flow_id(bundle, &release.flow_id))
        })
        .collect();
    store::write_releases(dir, &releases, requested_at_unix_ms)
}

fn is_guard_flow_id(bundle: &PolicyBundle, flow_id: &str) -> bool {
    bundle.flows.iter().any(|flow| {
        flow.id == flow_id && flow.tags.iter().any(|tag| tag == crate::flows::GUARD_TAG)
    })
}

fn decode_batch(bytes: &[u8]) -> Result<BlockReleaseBatch, CoreError> {
    if bytes.is_empty() {
        return Ok(BlockReleaseBatch::default());
    }
    BlockReleaseBatch::decode(bytes).map_err(|error| decode_error("BlockReleaseBatch", &error))
}

fn open_releases(releases: Vec<BlockRelease>, now_unix_ms: i64) -> Vec<BlockRelease> {
    releases
        .into_iter()
        .filter(|release| !release.flow_id.is_empty() && release.until_unix_ms > now_unix_ms)
        .collect()
}

fn draft(releases: &[BlockRelease], utc_offset_minutes: i32) -> PendingDraft {
    let payload = BlockReleaseBatch {
        releases: releases.to_vec(),
    }
    .encode_to_vec();
    PendingDraft {
        sentence: sentence(releases, utc_offset_minutes),
        kind: PendingKind::Loosen,
        op: EditOp {
            entity: "block_release".into(),
            entity_id: "block_release".into(),
            field_path: "grants".into(),
            body: Some(edit_op::Body::Replace(payload)),
        },
    }
}

fn label_of(release: &BlockRelease) -> String {
    store::label_of(release)
}

fn sentence(releases: &[BlockRelease], utc_offset_minutes: i32) -> String {
    if releases.is_empty() {
        return "Release the selected blocks.".to_owned();
    }
    let first = releases[0].until_unix_ms;
    if releases
        .iter()
        .all(|release| release.until_unix_ms == first)
    {
        let names: Vec<String> = releases.iter().map(label_of).collect();
        return format!(
            "Release {} until {}.",
            join_and(&names),
            clock_label(first, utc_offset_minutes)
        );
    }
    let parts: Vec<String> = releases
        .iter()
        .map(|release| {
            format!(
                "{} until {}",
                label_of(release),
                clock_label(release.until_unix_ms, utc_offset_minutes)
            )
        })
        .collect();
    format!("Release {}.", join_and(&parts))
}

fn join_and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        many => {
            let Some((last, rest)) = many.split_last() else {
                return String::new();
            };
            format!("{}, and {last}", rest.join(", "))
        }
    }
}

fn clock_label(until_unix_ms: i64, utc_offset_minutes: i32) -> String {
    let local = until_unix_ms.div_euclid(MINUTE_MS) + i64::from(utc_offset_minutes);
    let day = local.div_euclid(DAY_MINUTES);
    let minute = local.rem_euclid(DAY_MINUTES);
    let weekday = usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0);
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let hour24 = minute / 60;
    let mins = minute % 60;
    let hour12 = match hour24 % 12 {
        0 => 12,
        hour => hour,
    };
    let suffix = if hour24 < 12 { "AM" } else { "PM" };
    format!("{} {hour12}:{mins:02} {suffix}", DAYS[weekday])
}

#[cfg(test)]
#[path = "block_release_tests.rs"]
mod tests;
