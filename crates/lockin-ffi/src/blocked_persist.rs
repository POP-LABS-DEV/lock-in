//! Persist the live blocked-request log.
//!
//! The device restores from a local sealed file. The developer-sealed copy is
//! the one that can leave the device: only the matching private key opens it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lockin_crypto::{
    blocked_log_secret, open_blocked_log, open_blocked_log_local, seal_blocked_log,
    seal_blocked_log_local,
};
use lockin_proto::network::v1::BlockedRequests;
use prost::Message;

use crate::net;

const LOCAL_KEY: &str = "blocked-log.local";
const LOCAL_SEALED: &str = "blocked-requests.local";
const DEV_SEALED: &str = "blocked-requests.sealed";
const DEV_KEY: &str = "blocked-log.key";
const FLUSH_EVERY: Duration = Duration::from_secs(1);

struct Persist {
    dir: PathBuf,
    last_flush: Option<Instant>,
    dirty: bool,
}

static STATE: Mutex<Persist> = Mutex::new(Persist {
    dir: PathBuf::new(),
    last_flush: None,
    dirty: false,
});

fn state() -> std::sync::MutexGuard<'static, Persist> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Remember where this process should write the sealed log, then restore it.
pub fn set_dir(dir: String) {
    {
        let mut slot = state();
        slot.dir = PathBuf::from(dir);
        slot.dirty = false;
        slot.last_flush = None;
    }
    restore();
}

/// Mark the log dirty and write it when the last flush is old enough.
pub fn note() {
    let due = {
        let mut slot = state();
        if slot.dir.as_os_str().is_empty() {
            return;
        }
        slot.dirty = true;
        slot.last_flush.is_none_or(|at| at.elapsed() >= FLUSH_EVERY)
    };
    if due {
        flush();
    }
}

/// Write the current snapshot now.
pub fn flush() {
    let dir = {
        let slot = state();
        if slot.dir.as_os_str().is_empty() {
            return;
        }
        slot.dir.clone()
    };
    let Ok(bytes) = net::blocked_requests_bytes() else {
        return;
    };
    if write_sealed(&dir, &bytes).is_ok() {
        let mut slot = state();
        slot.dirty = false;
        slot.last_flush = Some(Instant::now());
    }
}

/// Flush a pending snapshot before the live session is replaced.
pub fn flush_if_dirty() {
    let dirty = state().dirty;
    if dirty {
        flush();
    }
}

/// Restore a saved log into a session that was just opened.
pub fn restore_open_session() {
    restore();
}

fn restore() {
    let dir = state().dir.clone();
    if dir.as_os_str().is_empty() {
        return;
    }
    let Ok(current) = net::blocked_requests_bytes() else {
        return;
    };
    if BlockedRequests::decode(current.as_slice())
        .map(|log| !log.entries.is_empty())
        .unwrap_or(false)
    {
        return;
    }
    let Some(bytes) = read_plain(&dir) else {
        return;
    };
    let Ok(snapshot) = BlockedRequests::decode(bytes.as_slice()) else {
        return;
    };
    let _ = net::restore_blocked_requests(snapshot);
}

fn write_sealed(dir: &Path, plaintext: &[u8]) -> Result<(), ()> {
    fs::create_dir_all(dir).map_err(|_| ())?;
    let local_key = load_or_create_local(dir)?;
    let local = seal_blocked_log_local(&local_key, plaintext).map_err(|_| ())?;
    let developer = seal_blocked_log(plaintext).map_err(|_| ())?;
    write_atomic(&dir.join(LOCAL_SEALED), &local)?;
    write_atomic(&dir.join(DEV_SEALED), &developer)?;
    Ok(())
}

fn read_plain(dir: &Path) -> Option<Vec<u8>> {
    if let (Ok(key), Ok(blob)) = (
        fs::read(dir.join(LOCAL_KEY)),
        fs::read(dir.join(LOCAL_SEALED)),
    ) && let Ok(key) = <[u8; 32]>::try_from(key.as_slice())
        && let Ok(plain) = open_blocked_log_local(&key, &blob)
    {
        return Some(plain);
    }
    let key_bytes = fs::read(dir.join(DEV_KEY)).ok()?;
    let secret = blocked_log_secret(&key_bytes).ok()?;
    let blob = fs::read(dir.join(DEV_SEALED)).ok()?;
    open_blocked_log(&secret, &blob).ok()
}

fn load_or_create_local(dir: &Path) -> Result<[u8; 32], ()> {
    let path = dir.join(LOCAL_KEY);
    if let Ok(bytes) = fs::read(&path) {
        return <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| ());
    }
    let key = lockin_crypto::random_bytes::<32>();
    lockin_crypto::write_secret(&path, &key).map_err(|_| ())?;
    Ok(key)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|_| ())?;
    fs::rename(&tmp, path).map_err(|_| ())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{close_test_session, lock_session, net_clear_blocked_requests, net_open};
    use lockin_proto::commitment::v1::NetworkProtections;
    use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};

    fn open_session() {
        let policy = NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            ..NetworkPolicy::default()
        }
        .encode_to_vec();
        net_open(
            vec![7; 32],
            policy,
            NetworkProtections::default().encode_to_vec(),
        )
        .unwrap();
    }

    #[test]
    fn a_sealed_log_survives_a_new_session_and_hides_the_host() {
        let _guard = lock_session();
        close_test_session();
        let dir =
            std::env::temp_dir().join(format!("lockin-blocked-persist-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        open_session();
        set_dir(dir.to_string_lossy().into_owned());
        net::net_set_dns_sink_uids(vec![42]).unwrap();
        let query = dns_query("api.production.wealthsimple.com");
        let reply =
            net::net_eval_dns_query(42, "com.wealthsimple.trade".to_owned(), query, 5_000).unwrap();
        assert!(!reply.is_empty());
        flush();
        let sealed = fs::read(dir.join(DEV_SEALED)).unwrap();
        assert!(
            !sealed
                .windows(b"wealthsimple".len())
                .any(|window| window == b"wealthsimple")
        );
        let local = fs::read(dir.join(LOCAL_SEALED)).unwrap();
        assert!(
            !local
                .windows(b"wealthsimple".len())
                .any(|window| window == b"wealthsimple")
        );

        close_test_session();
        open_session();
        set_dir(dir.to_string_lossy().into_owned());
        let restored =
            BlockedRequests::decode(net::net_blocked_requests().unwrap().as_slice()).unwrap();
        assert_eq!(restored.entries.len(), 1);
        assert_eq!(restored.entries[0].host, "api.production.wealthsimple.com");
        assert_eq!(restored.entries[0].reason, "Unsupported browser");

        net_clear_blocked_requests().unwrap();
        let _ = fs::remove_dir_all(&dir);
        close_test_session();
        set_dir(String::new());
    }

    fn dns_query(host: &str) -> Vec<u8> {
        let mut dns = vec![
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in host.split('.') {
            dns.push(u8::try_from(label.len()).expect("label"));
            dns.extend_from_slice(label.as_bytes());
        }
        dns.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01]);
        dns
    }
}
