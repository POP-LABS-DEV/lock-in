//! Live `EvalContext` for Mac window hits.

use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::EvalContext;
use lockin_proto::sync::v1::{PolicyBundle, RuntimeState};
use prost::Message;

use crate::ipc::DaemonState;

/// Fills grants, usage, signals, lockouts, and the trusted clock.
#[must_use]
pub fn desktop_context(
    state: &DaemonState,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
) -> EvalContext {
    let sync_store = lockin_sync::store::SyncStore::new(&state.paths.state_dir);
    let runtime = sync_store.load_runtime_state();
    let offset = DaemonState::local_utc_offset_minutes();
    let signals = lockin_sync::state_merge::effective_signals(&runtime, now_unix_ms, offset);
    let mut usage = crate::usage::local_usage_counters(&state.paths.state_dir, now_unix_ms, offset);
    usage.extend(lockin_sync::state_merge::combined_usage_counters(
        &sync_store.load_day_usage(),
    ));
    let day_starts_minute = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);
    let mut lockouts = runtime.lockouts;
    let mut strikes = runtime.strikes;
    let mut pauses = Vec::new();
    let mut reflects = Vec::new();
    if let Ok(bytes) = lockin_ffi::read_runtime(state.files_dir())
        && let Ok(local) = RuntimeState::decode(bytes.as_slice())
    {
        lockouts.extend(local.lockouts);
        strikes.extend(local.strikes);
        pauses = local.pauses;
        reflects = local.reflects;
    }
    let mut grants =
        crate::screen::with_block_releases(runtime.active_grants, &state.files_dir(), now_unix_ms);
    grants.extend(lockin_ffi::night_contract::effect_grants(
        &state.files_dir(),
        now_unix_ms,
        offset,
    ));
    EvalContext {
        now_unix_ms,
        trusted_unix_ms: state.trusted_unix_ms(now_unix_ms),
        utc_offset_minutes: offset,
        day_starts_minute,
        signals,
        usage,
        grants,
        lockouts,
        strikes,
        pauses,
        reflects,
        device_id: state.device_id.clone(),
        platform: i32::from(Platform::Macos),
        ..EvalContext::default()
    }
}
