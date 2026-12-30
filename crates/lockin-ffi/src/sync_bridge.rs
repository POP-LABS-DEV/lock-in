//! Thin `UniFFI` bindings over `lockin-sync` and `lockin-runtime` so Android and Linux share
//! the exact same CRDT bundle/state/usage mergers, `LBS1` buddy-signer writer, and unified
//! cross-platform service target catalog with zero drift.

#![allow(clippy::needless_pass_by_value)]

use std::path::Path;

use lockin_proto::sync::v1::{PolicyBundle, SyncedBuddyVault, SyncedDayUsage, SyncedRuntimeState};
use prost::Message;

use crate::{CoreError, decode_error};

/// Lossless CRDT merge of two encoded `PolicyBundle`s (replaces legacy Dart `bundle_merge.dart`).
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is invalid protobuf.
#[uniffi::export]
pub fn sync_merge_bundles(local: Vec<u8>, remote: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let local = PolicyBundle::decode(local.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let remote = PolicyBundle::decode(remote.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    Ok(lockin_sync::merge::merge_bundles(&local, &remote).encode_to_vec())
}

/// Lossless CRDT merge of two encoded `SyncedBuddyVault`s, also updating `buddy-signers` (`LBS1`)
/// in `files_dir` when non-empty.
///
/// # Errors
/// Returns [`CoreError::Decode`] or [`CoreError::Store`].
#[uniffi::export]
pub fn sync_merge_buddy_vault(
    files_dir: String,
    local: Vec<u8>,
    remote: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let local = SyncedBuddyVault::decode(local.as_slice())
        .map_err(|error| decode_error("SyncedBuddyVault", &error))?;
    let remote = SyncedBuddyVault::decode(remote.as_slice())
        .map_err(|error| decode_error("SyncedBuddyVault", &error))?;
    let merged = lockin_sync::state_merge::merge_buddy_vault(&local, &remote);
    if !files_dir.is_empty() {
        lockin_sync::state_merge::write_buddy_signers_lbs1(Path::new(&files_dir), &merged)
            .map_err(|err| CoreError::Store {
                reason: err.to_string(),
            })?;
    }
    Ok(merged.encode_to_vec())
}

/// Lossless CRDT merge of two encoded `SyncedRuntimeState`s (cross-device passes, grants, lockouts, signals).
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is invalid protobuf.
#[uniffi::export]
pub fn sync_merge_runtime_state(
    local: Vec<u8>,
    remote: Vec<u8>,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<Vec<u8>, CoreError> {
    let local = SyncedRuntimeState::decode(local.as_slice())
        .map_err(|error| decode_error("SyncedRuntimeState", &error))?;
    let remote = SyncedRuntimeState::decode(remote.as_slice())
        .map_err(|error| decode_error("SyncedRuntimeState", &error))?;
    Ok(lockin_sync::state_merge::merge_runtime_state(
        &local,
        &remote,
        now_unix_ms,
        utc_offset_minutes,
    )
    .encode_to_vec())
}

/// Lossless PN-Counter CRDT merge of two encoded `SyncedDayUsage` documents.
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is invalid protobuf.
#[uniffi::export]
pub fn sync_merge_day_usage(local: Vec<u8>, remote: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let local = SyncedDayUsage::decode(local.as_slice())
        .map_err(|error| decode_error("SyncedDayUsage", &error))?;
    let remote = SyncedDayUsage::decode(remote.as_slice())
        .map_err(|error| decode_error("SyncedDayUsage", &error))?;
    Ok(lockin_sync::state_merge::merge_day_usage(&local, &remote).encode_to_vec())
}

/// Stamps Lamport clocks and tombstones across a `before -> after` `PolicyBundle` edit.
///
/// # Errors
/// Returns [`CoreError::Decode`] when either input is invalid protobuf.
#[uniffi::export]
pub fn sync_stamp_bundle_diff(
    before: Vec<u8>,
    after: Vec<u8>,
    device_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let before = PolicyBundle::decode(before.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let mut after = PolicyBundle::decode(after.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    lockin_runtime::lamport::stamp_bundle_diff(&before, &mut after, &device_id, now_unix_ms);
    Ok(after.encode_to_vec())
}

/// Returns the canonical unified device ID for `files_dir` (migrating legacy seeds if present).
///
/// A Keystore or Keychain seed file is not 32 raw bytes. That file stays sealed.
/// The id then comes from the seed [`crate::tamper_log::set_device_seed`] already
/// put in process memory. A sealed file with no memory seed fails closed and is
/// not replaced.
///
/// # Errors
/// Returns [`CoreError::Store`] when key files cannot be loaded or created.
#[uniffi::export]
pub fn sync_device_id(files_dir: String) -> Result<String, CoreError> {
    let dir = Path::new(&files_dir);
    if let Some(id) = id_from_platform_seed(dir) {
        return Ok(id);
    }
    let id = lockin_runtime::identity::DeviceIdentity::load_or_create(dir).map_err(|err| {
        CoreError::Store {
            reason: err.to_string(),
        }
    })?;
    Ok(id.device_id)
}

fn id_from_platform_seed(dir: &Path) -> Option<String> {
    let path = dir.join(lockin_runtime::identity::ED25519_FILE);
    match std::fs::read(&path) {
        Ok(bytes) if bytes.len() == 32 => return None,
        Ok(bytes) if bytes.is_empty() => {}
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let seed = crate::tamper_log::held_device_seed()?;
    Some(lockin_crypto::device_id(
        &lockin_crypto::RelayKey::from_seed(&seed).public_key(),
    ))
}

#[cfg(test)]
mod tests {
    use super::sync_device_id;
    use crate::tamper_log::SeedGuard;
    use lockin_crypto::{RelayKey, device_id};
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lockin-sync-id-{name}-{}-{}",
            std::process::id(),
            name.len()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn a_raw_seed_file_still_names_the_device() {
        let _guard = SeedGuard::isolate();
        let dir = scratch("raw");
        let seed = [3u8; 32];
        std::fs::write(dir.join("device-ed25519.seed"), seed).expect("seed");
        let id = sync_device_id(dir.to_string_lossy().into_owned()).expect("id");
        assert_eq!(id, device_id(&RelayKey::from_seed(&seed).public_key()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sealed_seed_uses_memory_and_is_not_rewritten() {
        let seed = [11u8; 32];
        let _guard = SeedGuard::hold(seed);
        let dir = scratch("sealed");
        let sealed = b"LKS1-not-a-raw-seed".to_vec();
        std::fs::write(dir.join("device-ed25519.seed"), &sealed).expect("sealed");
        let id = sync_device_id(dir.to_string_lossy().into_owned()).expect("id");
        assert_eq!(id, device_id(&RelayKey::from_seed(&seed).public_key()));
        assert_eq!(
            std::fs::read(dir.join("device-ed25519.seed")).expect("file"),
            sealed
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sealed_seed_without_memory_fails_closed() {
        let _guard = SeedGuard::isolate();
        let dir = scratch("closed");
        let sealed = b"LKS1-not-a-raw-seed".to_vec();
        std::fs::write(dir.join("device-ed25519.seed"), &sealed).expect("sealed");
        let err = sync_device_id(dir.to_string_lossy().into_owned()).expect_err("closed");
        match err {
            crate::CoreError::Store { reason } => {
                assert!(reason.contains("key is not usable"), "{reason}");
            }
            other => panic!("expected store error, got {other}"),
        }
        assert_eq!(
            std::fs::read(dir.join("device-ed25519.seed")).expect("file"),
            sealed
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
