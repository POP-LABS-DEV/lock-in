//! Hash-chained tamper log.
//!
//! Each [`LogEntry`] is length-delimited in `tamper-log.pb`. The signature is
//! ed25519 over [`lockin_crypto::chain::link_hash`] of the [`TamperRecord`]
//! bytes, with the device seed in `device-ed25519.seed`.

#[cfg(test)]
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use lockin_crypto::{LogLink, RelayKey, link_hash, verify_chain};
use prost::Message;
use ring::rand::SecureRandom;

use lockin_proto::activity::v1::{LogEntry, TamperLog, TamperRecord, log_entry};

use crate::{CoreError, decode_error};

const SEED_NAME: &str = "device-ed25519.seed";
const LOG_NAME: &str = "tamper-log.pb";
const CHAIN: &str = "tamper_chain";

static LOG: Mutex<()> = Mutex::new(());
#[cfg(not(test))]
static MEMORY_SEED: Mutex<Option<[u8; 32]>> = Mutex::new(None);
#[cfg(test)]
thread_local! {
    static MEMORY_SEED: Cell<Option<[u8; 32]>> = const { Cell::new(None) };
}

fn gate() -> std::sync::MutexGuard<'static, ()> {
    LOG.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn memory_seed() -> Option<[u8; 32]> {
    #[cfg(test)]
    {
        MEMORY_SEED.with(Cell::get)
    }
    #[cfg(not(test))]
    {
        *MEMORY_SEED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn store_memory_seed(seed: Option<[u8; 32]>) {
    #[cfg(test)]
    {
        MEMORY_SEED.with(|slot| slot.set(seed));
    }
    #[cfg(not(test))]
    {
        *MEMORY_SEED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = seed;
    }
}

/// Seed the platform unwrapped for this process, if [`set_device_seed`] ran.
pub(crate) fn held_device_seed() -> Option<[u8; 32]> {
    memory_seed()
}

#[cfg(test)]
pub(crate) fn replace_device_seed(seed: Option<[u8; 32]>) {
    store_memory_seed(seed);
}

/// Saves the current in-memory seed and restores it when the test ends.
#[cfg(test)]
pub(crate) struct SeedGuard(Option<[u8; 32]>);

#[cfg(test)]
impl SeedGuard {
    pub(crate) fn isolate() -> Self {
        let previous = held_device_seed();
        replace_device_seed(None);
        Self(previous)
    }

    pub(crate) fn hold(seed: [u8; 32]) -> Self {
        let guard = Self::isolate();
        replace_device_seed(Some(seed));
        guard
    }
}

#[cfg(test)]
impl Drop for SeedGuard {
    fn drop(&mut self) {
        replace_device_seed(self.0);
    }
}

/// Holds a platform-unwrapped device seed in memory for this process.
///
/// Android Keystore and iOS Keychain keep the seed sealed or in the keychain.
/// Tamper-log signing uses this copy so the 32-byte file does not have to sit
/// in plaintext at rest.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when `seed` is not 32 bytes.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn set_device_seed(seed: Vec<u8>) -> Result<(), CoreError> {
    let _guard = gate();
    let seed = <[u8; 32]>::try_from(seed).map_err(|_| store("device_seed"))?;
    store_memory_seed(Some(seed));
    Ok(())
}

/// Reads `device-ed25519.seed`, or writes 32 new bytes when the file is missing or short.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the directory or the seed file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn ensure_device_seed(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let _guard = gate();
    let seed = ensure_seed(Path::new(&files_dir))?;
    Ok(seed.to_vec())
}

/// Appends one [`TamperRecord`] when its id is not already the last entry.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `record_bytes` is not a [`TamperRecord`].
/// Returns [`CoreError::Store`] when the log cannot be read, verified, or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn append_tamper(files_dir: String, record_bytes: Vec<u8>) -> Result<(), CoreError> {
    let _guard = gate();
    let record = TamperRecord::decode(record_bytes.as_slice())
        .map_err(|error| decode_error("TamperRecord", &error))?;
    let dir = Path::new(&files_dir);
    let mut entries = read_entries(dir)?;
    if let Some(last) = entries.last().and_then(tamper_of)
        && last.id == record.id
    {
        return Ok(());
    }
    if !entries.is_empty() {
        verify_entries(dir, &entries)?;
    }
    let seed = ensure_seed(dir)?;
    let (seq, prev) = match entries.last() {
        None => (1, [0u8; 32]),
        Some(last) => (last.seq.saturating_add(1), entry_hash(last)?),
    };
    let body = record.encode_to_vec();
    let hash = link_hash(seq, &prev, &body);
    let signature = RelayKey::from_seed(&seed).sign(&hash);
    entries.push(LogEntry {
        seq,
        prev_sha256: prev.to_vec(),
        at_unix_ms: record.at_unix_ms,
        record: Some(log_entry::Record::Tamper(record)),
        signature: signature.to_vec(),
    });
    write_entries(dir, &entries)
}

/// Encoded [`TamperLog`] of entries at or after `since_unix_ms`.
///
/// A missing file is an empty log. A signature or sequence that does not verify
/// is [`CoreError::Store`] with reason `tamper_chain`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read or the chain fails.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn tamper_log(files_dir: String, since_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    let _guard = gate();
    let entries = read_entries(Path::new(&files_dir))?;
    if entries.is_empty() {
        return Ok(TamperLog::default().encode_to_vec());
    }
    verify_entries(Path::new(&files_dir), &entries)?;
    let records = entries
        .into_iter()
        .filter_map(|entry| match entry.record {
            Some(log_entry::Record::Tamper(record)) => Some(record),
            _ => None,
        })
        .filter(|record| record.at_unix_ms >= since_unix_ms)
        .collect();
    Ok(TamperLog { records }.encode_to_vec())
}

fn ensure_seed(dir: &Path) -> Result<[u8; 32], CoreError> {
    let path = dir.join(SEED_NAME);
    if let Ok(bytes) = fs::read(&path) {
        if let Ok(seed) = <[u8; 32]>::try_from(bytes.as_slice()) {
            return Ok(seed);
        }
        if !bytes.is_empty() {
            return memory_seed().ok_or_else(|| store("device_seed"));
        }
    } else if let Some(seed) = memory_seed() {
        // Keychain-backed platforms (iOS) keep the seed in memory with no file on disk.
        return Ok(seed);
    }
    let mut seed = [0u8; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut seed)
        .map_err(|_| store("device_seed"))?;
    write_atomic(&path, &seed)?;
    Ok(seed)
}

fn verify_entries(dir: &Path, entries: &[LogEntry]) -> Result<(), CoreError> {
    let seed = load_seed(dir)?;
    let signer = RelayKey::from_seed(&seed).public_key();
    let mut links = Vec::with_capacity(entries.len());
    for entry in entries {
        let body = tamper_of(entry)
            .ok_or_else(|| store(CHAIN))?
            .encode_to_vec();
        let prev = fixed::<32>(&entry.prev_sha256).ok_or_else(|| store(CHAIN))?;
        let signature = fixed::<64>(&entry.signature).ok_or_else(|| store(CHAIN))?;
        links.push(LogLink {
            seq: entry.seq,
            prev,
            body,
            signature,
            signer,
        });
    }
    verify_chain(&links).map_err(|_| store(CHAIN))
}

fn load_seed(dir: &Path) -> Result<[u8; 32], CoreError> {
    if let Ok(bytes) = fs::read(dir.join(SEED_NAME))
        && let Ok(seed) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(seed);
    }
    memory_seed().ok_or_else(|| store(CHAIN))
}

fn entry_hash(entry: &LogEntry) -> Result<[u8; 32], CoreError> {
    let body = tamper_of(entry)
        .ok_or_else(|| store(CHAIN))?
        .encode_to_vec();
    let prev = fixed::<32>(&entry.prev_sha256).ok_or_else(|| store(CHAIN))?;
    Ok(link_hash(entry.seq, &prev, &body))
}

fn tamper_of(entry: &LogEntry) -> Option<&TamperRecord> {
    match &entry.record {
        Some(log_entry::Record::Tamper(record)) => Some(record),
        _ => None,
    }
}

fn read_entries(dir: &Path) -> Result<Vec<LogEntry>, CoreError> {
    let path = dir.join(LOG_NAME);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_store(&error)),
    };
    let mut rest = bytes.as_slice();
    let mut entries = Vec::new();
    while !rest.is_empty() {
        let entry = LogEntry::decode_length_delimited(&mut rest).map_err(|_| store(CHAIN))?;
        entries.push(entry);
    }
    Ok(entries)
}

fn write_entries(dir: &Path, entries: &[LogEntry]) -> Result<(), CoreError> {
    let mut bytes = Vec::new();
    for entry in entries {
        entry
            .encode_length_delimited(&mut bytes)
            .map_err(|_| store("tamper_log"))?;
    }
    write_atomic(&dir.join(LOG_NAME), &bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io_store(&error))?;
    }
    let temporary = temp_path(path);
    fs::write(&temporary, bytes).map_err(|error| io_store(&error))?;
    fs::rename(&temporary, path).map_err(|error| io_store(&error))?;
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lockin");
    path.with_file_name(format!("{name}.tmp"))
}

fn fixed<const N: usize>(bytes: &[u8]) -> Option<[u8; N]> {
    bytes.try_into().ok()
}

fn store(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

fn io_store(error: &std::io::Error) -> CoreError {
    CoreError::Store {
        reason: error.to_string(),
    }
}

#[cfg(test)]
#[path = "tamper_log_tests.rs"]
mod tests;
