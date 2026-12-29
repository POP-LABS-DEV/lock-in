//! One-file commit for `policy_store.pb`.
//!
//! The write is a temp file in the same directory, then one rename. `bundle_wire`
//! stays bytes. This module does not read `policy_bundle.pb`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use prost::Message;

use lockin_proto::sync::v1::{PolicyStore, RuntimeState};

const STORE_NAME: &str = "policy_store.pb";
const EMPTY_REVISION: i64 = 0;

/// The stored file did not match, or the bytes are not a `PolicyStore`.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommitError {
    /// `expected_revision` or `expected_state_revision` does not match the file.
    #[error("stale")]
    Stale,
    /// The file is not one `PolicyStore`, or its revision tag cannot be read.
    #[error("corrupt")]
    Corrupt,
    /// The directory or the file could not be read or written.
    #[error("{0}")]
    Io(String),
}

/// Replaces `policy_store.pb` when the stored revisions match.
///
/// `next` is one encoded [`PolicyStore`]. A missing file is created only when
/// both expected revisions are [`EMPTY_REVISION`]. A mismatch writes nothing.
/// The temp file is fsynced, then the parent directory, and only then renamed.
/// A failed fsync leaves the previous file in place. The directory is fsynced
/// again after the rename so the new directory entry is durable.
///
/// # Errors
///
/// Returns [`CommitError::Stale`] when a revision does not match.
/// Returns [`CommitError::Corrupt`] when the current file or `next` is not a store.
/// Returns [`CommitError::Io`] when the directory cannot be written.
#[must_use = "a stale commit leaves the previous file in place"]
pub fn commit(
    dir: &Path,
    expected_revision: i64,
    expected_state_revision: i64,
    next: &[u8],
) -> Result<(), CommitError> {
    match load(dir)? {
        Current::Missing => {
            if expected_revision != EMPTY_REVISION || expected_state_revision != EMPTY_REVISION {
                return Err(CommitError::Stale);
            }
        }
        Current::Present {
            revision,
            state_revision,
        } => {
            if revision != expected_revision || state_revision != expected_state_revision {
                return Err(CommitError::Stale);
            }
        }
    }
    if PolicyStore::decode(next).is_err() {
        return Err(CommitError::Corrupt);
    }
    let temporary = write_temp(dir, next)?;
    rename_temp(&temporary, &store_path(dir))
}

/// Reads `policy_store.pb`. The returned bytes are the file, not a re-encode.
///
/// # Errors
///
/// Returns [`CommitError::Corrupt`] when the file is not one `PolicyStore`.
/// Returns [`CommitError::Io`] when the file cannot be read.
#[must_use = "the caller needs the stored bytes"]
pub fn read_store(dir: &Path) -> Result<Vec<u8>, CommitError> {
    let path = store_path(dir);
    let bytes = fs::read(&path).map_err(|error| io_error(&path, &error))?;
    if PolicyStore::decode(bytes.as_slice()).is_err() {
        return Err(CommitError::Corrupt);
    }
    Ok(bytes)
}

/// Writes `policy_store.pb.tmp` and fsyncs it. [`commit`] renames that file.
///
/// A failed fsync deletes the temp file and returns before any rename.
///
/// # Errors
///
/// Returns [`CommitError::Io`] when the temp file cannot be written or fsynced.
#[must_use = "the temp path is what a crash leaves behind"]
pub(crate) fn write_temp(dir: &Path, bytes: &[u8]) -> Result<PathBuf, CommitError> {
    fs::create_dir_all(dir).map_err(|error| io_error(dir, &error))?;
    let temporary = temp_path(&store_path(dir));
    let wrote = write_synced(&temporary, bytes);
    if wrote.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    wrote.map(|()| temporary)
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), CommitError> {
    let mut file = File::create(path).map_err(|error| io_error(path, &error))?;
    file.write_all(bytes)
        .map_err(|error| io_error(path, &error))?;
    file.sync_all().map_err(|error| io_error(path, &error))
}

fn rename_temp(temporary: &Path, dest: &Path) -> Result<(), CommitError> {
    sync_parent(dest)?;
    fs::rename(temporary, dest).map_err(|error| io_error(dest, &error))?;
    // The new directory entry is durable only after this fsync.
    sync_parent(dest)
}

fn sync_parent(path: &Path) -> Result<(), CommitError> {
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Ok(());
    };
    let directory = File::open(parent).map_err(|error| io_error(parent, &error))?;
    directory
        .sync_all()
        .map_err(|error| io_error(parent, &error))
}

/// The open store, when `policy_store.pb` exists. `bundle_wire` is not decoded.
///
/// # Errors
///
/// Returns [`CommitError::Corrupt`] when the file is not one `PolicyStore`
/// or its revision tag cannot be read.
/// Returns [`CommitError::Io`] when the file cannot be read.
#[must_use = "the caller needs the stored revision and runtime"]
pub(crate) fn open_store(dir: &Path) -> Result<Option<OpenStore>, CommitError> {
    let Some(store) = decode_store(dir)? else {
        return Ok(None);
    };
    Ok(Some(OpenStore {
        revision: revision_of(&store.bundle_wire)?,
        state_revision: state_revision_of(store.runtime.as_ref()),
        runtime: store.runtime,
    }))
}

/// `bundle_wire` from `policy_store.pb`, or [`None`] when the file is missing.
///
/// The bytes are the stored field, not a re-encode.
///
/// # Errors
///
/// Returns [`CommitError::Corrupt`] when the file is not one `PolicyStore`.
/// Returns [`CommitError::Io`] when the file cannot be read.
#[must_use = "the caller needs the stored bundle bytes"]
pub(crate) fn stored_bundle(dir: &Path) -> Result<Option<Vec<u8>>, CommitError> {
    Ok(decode_store(dir)?.map(|store| store.bundle_wire))
}

/// Revisions and runtime copied forward by the next bundle commit.
#[derive(Debug, Clone)]
pub(crate) struct OpenStore {
    pub revision: i64,
    pub state_revision: i64,
    pub runtime: Option<RuntimeState>,
}

enum Current {
    Missing,
    Present { revision: i64, state_revision: i64 },
}

fn load(dir: &Path) -> Result<Current, CommitError> {
    Ok(match open_store(dir)? {
        None => Current::Missing,
        Some(open) => Current::Present {
            revision: open.revision,
            state_revision: open.state_revision,
        },
    })
}

fn decode_store(dir: &Path) -> Result<Option<PolicyStore>, CommitError> {
    let path = store_path(dir);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(&path, &error)),
    };
    PolicyStore::decode(bytes.as_slice())
        .map(Some)
        .map_err(|_| CommitError::Corrupt)
}

fn state_revision_of(runtime: Option<&RuntimeState>) -> i64 {
    runtime.map_or(0, |runtime| runtime.state_revision)
}

/// Field 1 of `bundle_wire` is the policy revision. The other bytes stay unread.
fn revision_of(bytes: &[u8]) -> Result<i64, CommitError> {
    if bytes.is_empty() {
        return Ok(0);
    }
    let (key, next) = take_varint(bytes, 0)?;
    let field = key >> 3;
    let wire = key & 0x7;
    if field == 1 {
        if wire != 0 {
            return Err(CommitError::Corrupt);
        }
        let (value, _) = take_varint(bytes, next)?;
        return Ok(i64::from_ne_bytes(value.to_ne_bytes()));
    }
    // Field 1 is the only revision tag. A bundle that starts on another field,
    // including field 0, has not set a revision.
    Ok(0)
}

fn take_varint(bytes: &[u8], mut index: usize) -> Result<(u64, usize), CommitError> {
    let mut value = 0u64;
    let mut shift = 0;
    while index < bytes.len() && shift < 64 {
        let byte = bytes[index];
        index += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((value, index));
        }
        shift += 7;
    }
    Err(CommitError::Corrupt)
}

fn store_path(dir: &Path) -> PathBuf {
    dir.join(STORE_NAME)
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lockin");
    path.with_file_name(format!("{name}.tmp"))
}

fn io_error(path: &Path, error: &io::Error) -> CommitError {
    CommitError::Io(format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::sync::v1::PolicyBundle;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lockin-policy-store-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn encoded(revision: i64, state_revision: i64) -> Vec<u8> {
        let bundle = PolicyBundle {
            revision,
            ..PolicyBundle::default()
        };
        PolicyStore {
            bundle_wire: bundle.encode_to_vec(),
            runtime: Some(RuntimeState {
                state_revision,
                ..RuntimeState::default()
            }),
        }
        .encode_to_vec()
    }

    fn assert_unchanged(dir: &Path, before: &[u8]) {
        assert_eq!(fs::read(store_path(dir)).expect("file"), before);
        assert!(!temp_path(&store_path(dir)).exists());
    }

    #[test]
    fn a_stale_revision_writes_nothing() {
        let dir = scratch("stale");
        let original = encoded(4, 9);
        commit(&dir, 0, 0, &original).expect("create");
        let before = fs::read(store_path(&dir)).expect("file");

        let next = encoded(5, 10);
        assert_eq!(commit(&dir, 3, 9, &next).unwrap_err(), CommitError::Stale);
        assert_unchanged(&dir, &before);
        assert_eq!(commit(&dir, 4, 8, &next).unwrap_err(), CommitError::Stale);
        assert_unchanged(&dir, &before);

        let missing = scratch("missing");
        assert_eq!(
            commit(&missing, 1, 0, &next).unwrap_err(),
            CommitError::Stale
        );
        assert!(!store_path(&missing).exists());
        assert!(!temp_path(&store_path(&missing)).exists());

        commit(&dir, 4, 9, &next).expect("matched revision");
        assert_eq!(fs::read(store_path(&dir)).expect("replaced"), next);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&missing);
    }

    #[test]
    fn a_rename_round_trips_opaque_bundle_bytes() {
        let dir = scratch("opaque");
        let opaque = b"\xff\x00not-a-valid-bundle".to_vec();
        assert!(PolicyBundle::decode(opaque.as_slice()).is_err());
        let next = PolicyStore {
            bundle_wire: opaque.clone(),
            runtime: Some(RuntimeState {
                state_revision: 2,
                ..RuntimeState::default()
            }),
        }
        .encode_to_vec();
        commit(&dir, 0, 0, &next).expect("commit");
        assert_eq!(fs::read(store_path(&dir)).expect("file"), next);
        assert_eq!(read_store(&dir).expect("read"), next);
        let stored = PolicyStore::decode(next.as_slice()).expect("store");
        assert_eq!(stored.bundle_wire, opaque);
        assert!(!temp_path(&store_path(&dir)).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopping_before_rename_leaves_the_previous_file() {
        let dir = scratch("crash");
        let original = encoded(1, 1);
        commit(&dir, 0, 0, &original).expect("create");
        let next = encoded(2, 2);
        let temporary = write_temp(&dir, &next).expect("stage");
        assert_eq!(temporary, temp_path(&store_path(&dir)));
        assert_eq!(fs::read(&temporary).expect("temp"), next);
        assert_eq!(fs::read(store_path(&dir)).expect("previous"), original);
        assert_eq!(read_store(&dir).expect("read"), original);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_file_is_an_error() {
        let dir = scratch("corrupt");
        let path = store_path(&dir);
        let garbage = b"\xffnot-a-policy-store";
        fs::write(&path, garbage).expect("seed");
        assert_eq!(
            commit(&dir, 0, 0, &encoded(1, 1)).unwrap_err(),
            CommitError::Corrupt
        );
        assert_eq!(fs::read(&path).expect("file"), garbage);
        assert!(!temp_path(&path).exists());
        assert_eq!(read_store(&dir).unwrap_err(), CommitError::Corrupt);
        let _ = fs::remove_dir_all(&dir);
    }
}
