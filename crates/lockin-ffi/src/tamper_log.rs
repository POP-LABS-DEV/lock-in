//! Hash-chained tamper log.
//!
//! Each [`LogEntry`] is length-delimited in `tamper-log.pb`. The signature is
//! ed25519 over [`lockin_crypto::chain::link_hash`] of the [`TamperRecord`]
//! bytes, with the device seed in `device-ed25519.seed`.

#[cfg(test)]
use std::cell::Cell;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use lockin_crypto::{LogLink, RelayKey, link_hash, verify_chain};
use prost::Message;
use ring::digest::{SHA256, digest};
use ring::rand::SecureRandom;

use lockin_proto::activity::v1::{LogEntry, TamperLog, TamperRecord, log_entry};

use crate::{CoreError, decode_error};

const SEED_NAME: &str = "device-ed25519.seed";
const LOG_NAME: &str = "tamper-log.pb";
const CHAIN: &str = "tamper_chain";
const MAX_CACHED_DIRS: usize = 8;
const RACILY_CLEAN_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    len: u64,
    #[cfg(unix)]
    mtime: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    modified: Option<SystemTime>,
}

impl FileStamp {
    fn of(path: &Path) -> Result<Option<Self>, CoreError> {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_store(&error)),
        };
        Ok(Some(Self {
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
            len: meta.len(),
            #[cfg(unix)]
            mtime: meta.mtime(),
            #[cfg(unix)]
            mtime_nsec: meta.mtime_nsec(),
            #[cfg(unix)]
            ctime: meta.ctime(),
            #[cfg(unix)]
            ctime_nsec: meta.ctime_nsec(),
            modified: meta.modified().ok(),
        }))
    }

    /// True when the file was modified recently enough that an in-place rewrite could share
    /// the same filesystem timestamp granularity. In that window callers confirm raw bytes
    /// via SHA-256 before trusting the cached chain verification.
    fn is_racily_clean(self) -> bool {
        let Some(modified) = self.modified else {
            return true;
        };
        SystemTime::now()
            .duration_since(modified)
            .map_or(true, |age| age < RACILY_CLEAN_WINDOW)
    }
}

struct VerifiedLog {
    stamp: FileStamp,
    raw_sha256: [u8; 32],
    seed: [u8; 32],
    last_seq: u64,
    last_hash: [u8; 32],
    records: Vec<TamperRecord>,
}

#[derive(Default)]
struct LogState {
    cache: Vec<(PathBuf, VerifiedLog)>,
    #[cfg(test)]
    verify_runs: Vec<(PathBuf, u64)>,
}

static LOG: Mutex<LogState> = Mutex::new(LogState {
    cache: Vec::new(),
    #[cfg(test)]
    verify_runs: Vec::new(),
});
#[cfg(not(test))]
static MEMORY_SEED: Mutex<Option<[u8; 32]>> = Mutex::new(None);
#[cfg(test)]
thread_local! {
    static MEMORY_SEED: Cell<Option<[u8; 32]>> = const { Cell::new(None) };
}

fn gate() -> std::sync::MutexGuard<'static, LogState> {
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
    let mut state = gate();
    let record = TamperRecord::decode(record_bytes.as_slice())
        .map_err(|error| decode_error("TamperRecord", &error))?;
    let dir = Path::new(&files_dir);
    let path = dir.join(LOG_NAME);
    let stamp = FileStamp::of(&path)?;

    let (seed, mut raw_bytes, mut records, seq, prev) = match stamp {
        None => {
            evict_cache(&mut state.cache, dir);
            let seed = ensure_seed(dir)?;
            (seed, Vec::new(), Vec::new(), 1, [0u8; 32])
        }
        Some(stamp) if stamp.len == 0 => {
            evict_cache(&mut state.cache, dir);
            let seed = ensure_seed(dir)?;
            (seed, Vec::new(), Vec::new(), 1, [0u8; 32])
        }
        Some(stamp) => {
            let seed = load_seed(dir)?;
            let raw = read_log_bytes(&path)?;
            let raw_hash = sha256_bytes(&raw);
            if let Some(cached) = find_cached(&state.cache, dir)
                && cached.seed == seed
                && cached.stamp == stamp
                && cached.raw_sha256 == raw_hash
            {
                if cached
                    .records
                    .last()
                    .is_some_and(|last| last.id == record.id)
                {
                    return Ok(());
                }
                let next_seq = cached.last_seq.saturating_add(1);
                let prev = cached.last_hash;
                let existing = cached.records.clone();
                (seed, raw, existing, next_seq, prev)
            } else {
                let entries = decode_entries(&raw)?;
                if let Some(last) = entries.last().and_then(tamper_of)
                    && last.id == record.id
                {
                    return Ok(());
                }
                let verified =
                    verify_and_extract(&mut state, dir, seed, &entries, stamp, raw_hash)?;
                let next_seq = verified.last_seq.saturating_add(1);
                let prev = verified.last_hash;
                let existing = verified.records.clone();
                store_cache(&mut state.cache, dir, verified);
                (seed, raw, existing, next_seq, prev)
            }
        }
    };

    let body = record.encode_to_vec();
    let hash = link_hash(seq, &prev, &body);
    let signature = RelayKey::from_seed(&seed).sign(&hash);
    let entry = LogEntry {
        seq,
        prev_sha256: prev.to_vec(),
        at_unix_ms: record.at_unix_ms,
        record: Some(log_entry::Record::Tamper(record.clone())),
        signature: signature.to_vec(),
    };
    entry
        .encode_length_delimited(&mut raw_bytes)
        .map_err(|_| store("tamper_log"))?;
    write_atomic(&path, &raw_bytes)?;

    if let Some(new_stamp) = FileStamp::of(&path)? {
        records.push(record);
        store_cache(
            &mut state.cache,
            dir,
            VerifiedLog {
                stamp: new_stamp,
                raw_sha256: sha256_bytes(&raw_bytes),
                seed,
                last_seq: seq,
                last_hash: hash,
                records,
            },
        );
    } else {
        evict_cache(&mut state.cache, dir);
    }
    Ok(())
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
    let mut state = gate();
    let dir = Path::new(&files_dir);
    let path = dir.join(LOG_NAME);
    let Some(stamp) = FileStamp::of(&path)? else {
        evict_cache(&mut state.cache, dir);
        return Ok(TamperLog::default().encode_to_vec());
    };
    if stamp.len == 0 {
        evict_cache(&mut state.cache, dir);
        return Ok(TamperLog::default().encode_to_vec());
    }
    let seed = load_seed(dir)?;

    let mut prefetched: Option<(Vec<u8>, [u8; 32])> = None;
    if let Some(cached) = find_cached(&state.cache, dir)
        && cached.seed == seed
        && cached.stamp == stamp
    {
        if !stamp.is_racily_clean() {
            return Ok(encode_since(&cached.records, since_unix_ms));
        }
        let raw = read_log_bytes(&path)?;
        let raw_hash = sha256_bytes(&raw);
        if cached.raw_sha256 == raw_hash {
            return Ok(encode_since(&cached.records, since_unix_ms));
        }
        prefetched = Some((raw, raw_hash));
    }

    let (raw, raw_hash) = if let Some(pair) = prefetched {
        pair
    } else {
        let raw = read_log_bytes(&path)?;
        let hash = sha256_bytes(&raw);
        (raw, hash)
    };
    let entries = decode_entries(&raw)?;
    if entries.is_empty() {
        evict_cache(&mut state.cache, dir);
        return Ok(TamperLog::default().encode_to_vec());
    }
    let verified = verify_and_extract(&mut state, dir, seed, &entries, stamp, raw_hash)?;
    let encoded = encode_since(&verified.records, since_unix_ms);
    store_cache(&mut state.cache, dir, verified);
    Ok(encoded)
}

fn encode_since(records: &[TamperRecord], since_unix_ms: i64) -> Vec<u8> {
    let filtered = records
        .iter()
        .filter(|record| record.at_unix_ms >= since_unix_ms)
        .cloned()
        .collect();
    TamperLog { records: filtered }.encode_to_vec()
}

fn find_cached<'a>(cache: &'a [(PathBuf, VerifiedLog)], dir: &Path) -> Option<&'a VerifiedLog> {
    cache
        .iter()
        .find(|(cached_dir, _)| cached_dir == dir)
        .map(|(_, entry)| entry)
}

fn evict_cache(cache: &mut Vec<(PathBuf, VerifiedLog)>, dir: &Path) {
    cache.retain(|(cached_dir, _)| cached_dir != dir);
}

fn store_cache(cache: &mut Vec<(PathBuf, VerifiedLog)>, dir: &Path, entry: VerifiedLog) {
    evict_cache(cache, dir);
    if cache.len() >= MAX_CACHED_DIRS {
        cache.remove(0);
    }
    cache.push((dir.to_path_buf(), entry));
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let d = digest(&SHA256, bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

fn read_log_bytes(path: &Path) -> Result<Vec<u8>, CoreError> {
    fs::read(path).map_err(|error| io_store(&error))
}

fn decode_entries(bytes: &[u8]) -> Result<Vec<LogEntry>, CoreError> {
    let mut rest = bytes;
    let mut entries = Vec::new();
    while !rest.is_empty() {
        let entry = LogEntry::decode_length_delimited(&mut rest).map_err(|_| store(CHAIN))?;
        entries.push(entry);
    }
    Ok(entries)
}

fn verify_and_extract(
    state: &mut LogState,
    dir: &Path,
    seed: [u8; 32],
    entries: &[LogEntry],
    stamp: FileStamp,
    raw_sha256: [u8; 32],
) -> Result<VerifiedLog, CoreError> {
    #[cfg(test)]
    {
        if let Some((_, count)) = state
            .verify_runs
            .iter_mut()
            .find(|(cached_dir, _)| cached_dir == dir)
        {
            *count = count.saturating_add(1);
        } else {
            state.verify_runs.push((dir.to_path_buf(), 1));
        }
    }
    #[cfg(not(test))]
    let _ = (state, dir);

    let signer = RelayKey::from_seed(&seed).public_key();
    let mut links = Vec::with_capacity(entries.len());
    let mut records = Vec::with_capacity(entries.len());
    for entry in entries {
        let record = tamper_of(entry).ok_or_else(|| store(CHAIN))?;
        let body = record.encode_to_vec();
        let prev = fixed::<32>(&entry.prev_sha256).ok_or_else(|| store(CHAIN))?;
        let signature = fixed::<64>(&entry.signature).ok_or_else(|| store(CHAIN))?;
        links.push(LogLink {
            seq: entry.seq,
            prev,
            body,
            signature,
            signer,
        });
        records.push(record.clone());
    }
    verify_chain(&links).map_err(|_| store(CHAIN))?;
    let last_link = links.last().ok_or_else(|| store(CHAIN))?;
    let last_hash = link_hash(last_link.seq, &last_link.prev, &last_link.body);
    Ok(VerifiedLog {
        stamp,
        raw_sha256,
        seed,
        last_seq: last_link.seq,
        last_hash,
        records,
    })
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

fn load_seed(dir: &Path) -> Result<[u8; 32], CoreError> {
    if let Ok(bytes) = fs::read(dir.join(SEED_NAME))
        && let Ok(seed) = <[u8; 32]>::try_from(bytes.as_slice())
    {
        return Ok(seed);
    }
    memory_seed().ok_or_else(|| store(CHAIN))
}

fn tamper_of(entry: &LogEntry) -> Option<&TamperRecord> {
    match &entry.record {
        Some(log_entry::Record::Tamper(record)) => Some(record),
        _ => None,
    }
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
