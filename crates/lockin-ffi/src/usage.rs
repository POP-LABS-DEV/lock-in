//! Usage fold, quota warnings, and the on-device week.
//! Messages stay protobuf bytes.

use std::collections::BTreeMap;

use prost::Message;

use lockin_policy::{ActivitySource, SampleAt, fold_counters, quota_warnings, rebuild_activity};
use lockin_proto::activity::v1::{ActivityLog, TamperLog};
use lockin_proto::policy::v1::EvalContext;
use lockin_proto::sync::v1::PolicyBundle;

use crate::{CoreError, decode_error};

/// One local notification. The same flow, threshold, and window are not posted twice.
#[derive(uniffi::Record)]
pub struct UsageWarning {
    pub flow_id: String,
    pub threshold_minutes: i32,
    pub window_start_unix_ms: i64,
}

/// Folds `ActivityLog.samples` into an `EvalContext` whose `usage` is the counters.
///
/// `sample_offsets` is the UTC offset, in minutes, at each sample's start.
/// A missing offset uses `now_offset_minutes`.
///
/// # Errors
/// Returns `CoreError::Decode` when `samples` is not an `ActivityLog`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn fold_usage(
    samples: Vec<u8>,
    sample_offsets: Vec<i32>,
    day_starts_minute: i32,
    now_unix_ms: i64,
    now_offset_minutes: i32,
) -> Result<Vec<u8>, CoreError> {
    let log = ActivityLog::decode(samples.as_slice())
        .map_err(|error| decode_error("ActivityLog", &error))?;
    let folded: Vec<SampleAt> = log
        .samples
        .into_iter()
        .enumerate()
        .map(|(index, sample)| SampleAt {
            utc_offset_minutes: sample_offsets
                .get(index)
                .copied()
                .unwrap_or(now_offset_minutes),
            sample,
        })
        .collect();
    let context = EvalContext {
        now_unix_ms,
        utc_offset_minutes: now_offset_minutes,
        day_starts_minute,
        usage: fold_counters(&folded, day_starts_minute, now_unix_ms, now_offset_minutes),
        ..EvalContext::default()
    };
    Ok(context.encode_to_vec())
}

/// Quota warnings for the foreground package. An empty threshold list warns for nothing.
///
/// # Errors
/// Returns `CoreError::Decode` when `bundle` or `context` is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn usage_warnings(
    bundle: Vec<u8>,
    context: Vec<u8>,
    foreground_package: String,
    thresholds: Vec<i32>,
) -> Result<Vec<UsageWarning>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let context = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    Ok(quota_warnings(
        &bundle,
        &context.usage,
        &foreground_package,
        &thresholds,
        context.now_unix_ms,
        context.utc_offset_minutes,
        context.day_starts_minute,
    )
    .into_iter()
    .map(|warning| UsageWarning {
        flow_id: warning.flow_id,
        threshold_minutes: warning.threshold_minutes,
        window_start_unix_ms: warning.window_start_unix_ms,
    })
    .collect())
}

/// Rewrites rollups, insights, and the current review. Older rows are dropped.
///
/// # Errors
/// Returns `CoreError::Decode` when `log`, `bundle`, or `tampers` is not valid protobuf.
#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::implicit_hasher
)]
pub fn derive_activity(
    log: Vec<u8>,
    bundle: Vec<u8>,
    tampers: Vec<u8>,
    sample_offsets: Vec<i32>,
    block_offsets: Vec<i32>,
    grant_offsets: Vec<i32>,
    tamper_offsets: Vec<i32>,
    labels: std::collections::HashMap<String, String>,
    now_unix_ms: i64,
    now_offset_minutes: i32,
) -> Result<Vec<u8>, CoreError> {
    let log =
        ActivityLog::decode(log.as_slice()).map_err(|error| decode_error("ActivityLog", &error))?;
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let tampers = if tampers.is_empty() {
        TamperLog::default()
    } else {
        TamperLog::decode(tampers.as_slice()).map_err(|error| decode_error("TamperLog", &error))?
    };
    let labels = labels.into_iter().collect::<BTreeMap<_, _>>();
    let derived = rebuild_activity(&ActivitySource {
        log: &log,
        sample_offsets: &sample_offsets,
        block_offsets: &block_offsets,
        grant_offsets: &grant_offsets,
        tampers: &tampers.records,
        tamper_offsets: &tamper_offsets,
        bundle: &bundle,
        labels: &labels,
        now_unix_ms,
        now_offset_minutes,
    });
    Ok(derived.encode_to_vec())
}
