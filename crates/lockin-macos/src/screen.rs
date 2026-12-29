//! ScreenCaptureKit frames into lockin-vision when Screen Recording is granted.
//!
//! Missing permission reports `SENSOR_SCREEN_WATCH` degraded and does not crash.

use lockin_proto::detect::v1::ScreenWatchStatus;
use lockin_proto::policy::v1::{Decision, Verdict};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::host::HostLink;

/// Adult screen-check extension id, matching Linux.
pub const ADULT_SCREEN_EXTENSION_ID: &str = "lock-in.extension.vision.adult";

/// Probe Screen Recording permission. Does not capture when denied.
#[must_use]
pub fn permission_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        preflight_screen_capture()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[cfg(target_os = "macos")]
fn preflight_screen_capture() -> bool {
    #![allow(unsafe_code)]
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Bytes the Flutter `screenStatus` method returns.
#[must_use]
pub fn screen_status_bytes_for_bundle(_bundle: &PolicyBundle) -> Vec<u8> {
    if permission_granted() {
        let status = lockin_ffi::screen::screen_status();
        ScreenWatchStatus {
            watch_down: status.watch_down,
            since_unix_ms: status.since_unix_ms,
            weight_file: status.weight_file,
            reason: status.reason,
        }
        .encode_to_vec()
    } else {
        ScreenWatchStatus {
            watch_down: true,
            since_unix_ms: crate::ipc::DaemonState::now_unix_ms(),
            weight_file: String::new(),
            reason: "SENSOR_SCREEN_WATCH degraded: Screen Recording permission is missing"
                .to_owned(),
        }
        .encode_to_vec()
    }
}

/// Drop downloaded weights. No-op when the directory is missing.
pub fn purge_vision_weights(paths: &crate::paths::MacPaths) {
    let dir = paths.state_dir.join("vision/weights");
    let _ = std::fs::remove_dir_all(dir);
}

/// Local block-release grants joined onto the grants already loaded for evaluation.
///
/// A grant this device turned back on is dropped even when the sync store still has it.
#[must_use]
pub fn with_block_releases(
    mut grants: Vec<lockin_proto::commitment::v1::Grant>,
    files_dir: &str,
    now_unix_ms: i64,
) -> Vec<lockin_proto::commitment::v1::Grant> {
    if let Ok(revoked) =
        lockin_ffi::block_release::block_release_revoked_ids(files_dir.to_owned(), now_unix_ms)
    {
        grants.retain(|grant| !revoked.iter().any(|id| id == &grant.id));
    }
    let Ok(encoded) =
        lockin_ffi::block_release::block_release_grants(files_dir.to_owned(), now_unix_ms)
    else {
        return grants;
    };
    for bytes in encoded {
        let Ok(grant) = lockin_proto::commitment::v1::Grant::decode(bytes.as_slice()) else {
            continue;
        };
        if let Some(existing) = grants.iter_mut().find(|existing| existing.id == grant.id) {
            if grant.ends_at_unix_ms > existing.ends_at_unix_ms {
                *existing = grant;
            }
        } else {
            grants.push(grant);
        }
    }
    grants
}

/// Folds local block-release grants into the sync store so the next sync publishes them.
pub fn publish_block_releases(state_dir: &std::path::Path, now_unix_ms: i64) {
    let files = state_dir.to_string_lossy().into_owned();
    let store = lockin_sync::store::SyncStore::new(state_dir);
    let mut runtime = store.load_runtime_state();
    let before = runtime.active_grants.len();
    let ends: Vec<i64> = runtime
        .active_grants
        .iter()
        .map(|grant| grant.ends_at_unix_ms)
        .collect();
    let before_revoked = runtime.revoked_grant_ids.clone();
    if let Ok(revoked) =
        lockin_ffi::block_release::block_release_revoked_ids(files.clone(), now_unix_ms)
    {
        for id in revoked {
            if !runtime.revoked_grant_ids.iter().any(|have| have == &id) {
                runtime.revoked_grant_ids.push(id);
            }
        }
    }
    runtime.active_grants = with_block_releases(runtime.active_grants, &files, now_unix_ms);
    let same = runtime.active_grants.len() == before
        && runtime
            .active_grants
            .iter()
            .map(|grant| grant.ends_at_unix_ms)
            .eq(ends)
        && runtime.revoked_grant_ids == before_revoked;
    if !same {
        let _ = store.save_runtime_state(&runtime);
    }
}

/// Reconcile screen watch after a bundle change. Never panics on missing permission.
pub fn spawn_reconcile_screen_watch(state: crate::ipc::DaemonState, bundle: Vec<u8>) {
    if !permission_granted() {
        tracing::warn!("SENSOR_SCREEN_WATCH degraded: Screen Recording permission is missing");
        return;
    }
    let catalog = catalog_path(&state);
    let weights = state.paths.state_dir.join("vision/weights");
    let _ = std::fs::create_dir_all(&weights);
    let now = crate::ipc::DaemonState::now_unix_ms();
    let status = lockin_ffi::screen::screen_open(
        catalog,
        weights.to_string_lossy().into_owned(),
        bundle,
        String::new(),
        now,
    );
    if status.watch_down {
        tracing::warn!(reason = %status.reason, "screen watch down");
    }
}

fn catalog_path(state: &crate::ipc::DaemonState) -> String {
    let candidates = [
        state.paths.state_dir.join("models.toml"),
        std::path::PathBuf::from("catalog/models.toml"),
        std::path::PathBuf::from("/Library/Lock-In/models.toml"),
    ];
    for path in candidates {
        if path.exists() {
            return path.to_string_lossy().into_owned();
        }
    }
    "catalog/models.toml".to_owned()
}

/// Decode a JPEG/PNG frame and score it. Returns a block verdict on a category hit.
#[must_use]
pub fn score_frame(app_id: &str, encoded: &[u8], now_unix_ms: i64) -> Option<Verdict> {
    if !permission_granted() {
        return None;
    }
    let img = image::load_from_memory(encoded).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    let result = lockin_ffi::screen::screen_observe(
        app_id.to_owned(),
        img.into_raw(),
        width,
        height,
        now_unix_ms,
    );
    if result.verdict.is_empty() {
        return None;
    }
    Verdict::decode(result.verdict.as_slice())
        .ok()
        .filter(|v| v.decision() == Decision::Block)
}

/// Ask the host for a frame when permission is granted.
pub async fn request_capture(host: &HostLink, app_id: &str) {
    if permission_granted() {
        host.capture(app_id).await;
    }
}

/// Live eval context for active-block queries.
#[must_use]
pub fn build_live_eval_context(
    state: &crate::ipc::DaemonState,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
) -> lockin_proto::policy::v1::EvalContext {
    crate::window::eval::desktop_context(state, bundle, now_unix_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_permission_is_degraded_not_healthy() {
        if permission_granted() {
            return;
        }
        let bytes = screen_status_bytes_for_bundle(&PolicyBundle::default());
        let status = ScreenWatchStatus::decode(bytes.as_slice()).unwrap();
        assert!(status.watch_down);
        assert!(status.reason.contains("SENSOR_SCREEN_WATCH"));
        assert!(score_frame("com.apple.Safari", &[0xff, 0xd8], 1).is_none());
    }
}
