//! Durable on-disk sync state (`sync-state.json`, `account.key`, `relay.addr`, and cached E2EE state blobs).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use lockin_crypto::{random_account_key, write_secret};
use lockin_proto::sync::v1::{
    SyncedAccountProfile, SyncedBuddyVault, SyncedDayUsage, SyncedDeviceApps, SyncedRuntimeState,
};
use prost::Message;
use serde::{Deserialize, Serialize};

pub const SYNC_STATE_FILE: &str = "sync-state.json";
pub const ACCOUNT_KEY_FILE: &str = "account.key";
pub const RELAY_ADDR_FILE: &str = "relay.addr";
pub const BUDDY_VAULT_FILE: &str = "synced-buddy-vault.pb";
pub const RUNTIME_STATE_FILE: &str = "synced-runtime-state.pb";
pub const DAY_USAGE_FILE: &str = "synced-day-usage.pb";
pub const DEVICE_APPS_FILE: &str = "synced-device-apps.pb";
pub const ACCOUNT_PROFILE_FILE: &str = "synced-account-profile.pb";

pub const DEFAULT_RELAY_ADDR: &str = "https://lockin.poplabs.dev";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("proto: {0}")]
    Proto(#[from] prost::DecodeError),
    #[error("crypto: {0}")]
    Crypto(#[from] lockin_crypto::CryptoError),
    #[error("invalid account key length")]
    InvalidKey,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncMetadata {
    pub account_id: String,
    pub device_id: String,
    pub display_name: String,
    #[serde(default)]
    pub custom_display_name: String,
    pub session_token: String,
    pub session_expires_at_unix_ms: i64,
    pub self_version: i64,
    pub key_epoch: u32,
    #[serde(default)]
    pub state_versions: HashMap<String, i64>,
    #[serde(default)]
    pub channel_counters: HashMap<String, u64>,
    pub last_synced_unix_ms: i64,
}

pub struct SyncStore {
    dir: PathBuf,
}

impl SyncStore {
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Loads persisted `SyncMetadata`, or returns default empty metadata if absent.
    ///
    /// # Errors
    /// Returns an error if the file exists but cannot be read or parsed.
    pub fn load_meta(&self) -> Result<SyncMetadata, StoreError> {
        let path = self.dir.join(SYNC_STATE_FILE);
        if !path.exists() {
            return Ok(SyncMetadata::default());
        }
        let text = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Persists `SyncMetadata` atomically with `0600` permissions.
    ///
    /// # Errors
    /// Returns an error if writing fails.
    pub fn save_meta(&self, meta: &SyncMetadata) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(meta)?;
        let tmp = self.dir.join(format!("{SYNC_STATE_FILE}.tmp"));
        write_secret(&tmp, &bytes)?;
        fs::rename(&tmp, self.dir.join(SYNC_STATE_FILE))?;
        Ok(())
    }

    /// Allocates and persists the next monotonic counter (>0) for `channel`.
    ///
    /// # Errors
    /// Returns an error if metadata persistence fails.
    pub fn next_counter(&self, meta: &mut SyncMetadata, channel: &str) -> Result<u64, StoreError> {
        let entry = meta.channel_counters.entry(channel.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
        let value = *entry;
        self.save_meta(meta)?;
        Ok(value)
    }

    /// Reads the configured relay address (`LOCKIN_RELAY_ADDR` env -> `relay.addr` -> default).
    #[must_use]
    pub fn relay_addr(&self) -> String {
        if let Ok(env_addr) = std::env::var("LOCKIN_RELAY_ADDR") {
            let trimmed = env_addr.trim();
            if !trimmed.is_empty() {
                return normalize_relay_url(trimmed);
            }
        }
        if let Ok(text) = fs::read_to_string(self.dir.join(RELAY_ADDR_FILE)) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return normalize_relay_url(trimmed);
            }
        }
        DEFAULT_RELAY_ADDR.to_owned()
    }

    /// Persists a custom relay URL.
    ///
    /// # Errors
    /// Returns an IO error if the file cannot be written.
    pub fn save_relay_addr(&self, addr: &str) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        fs::write(self.dir.join(RELAY_ADDR_FILE), normalize_relay_url(addr))?;
        Ok(())
    }

    /// Returns true if a 32-byte `account.key` is already persisted locally.
    #[must_use]
    pub fn has_account_key(&self) -> bool {
        self.dir.join(ACCOUNT_KEY_FILE).is_file()
            || self.dir.join("buddy").join(ACCOUNT_KEY_FILE).is_file()
    }

    /// Loads the 32-byte symmetric `account.key`, or creates a new random key if absent.
    ///
    /// # Errors
    /// Returns an error if an existing file has an invalid length or cannot be written.
    pub fn load_or_create_account_key(&self) -> Result<[u8; 32], StoreError> {
        let path = self.dir.join(ACCOUNT_KEY_FILE);
        let legacy = self.dir.join("buddy").join(ACCOUNT_KEY_FILE);
        if path.exists() {
            return read_32(&path);
        }
        if legacy.exists() {
            let key = read_32(&legacy)?;
            write_secret(&path, &key)?;
            return Ok(key);
        }
        let key = random_account_key();
        write_secret(&path, &key)?;
        Ok(key)
    }

    /// Overwrites the 32-byte symmetric `account.key` (mode `0600`).
    ///
    /// # Errors
    /// Returns an error if writing fails.
    pub fn save_account_key(&self, key: &[u8; 32]) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        write_secret(&self.dir.join(ACCOUNT_KEY_FILE), key)?;
        Ok(())
    }

    /// Loads cached `SyncedBuddyVault`.
    #[must_use]
    pub fn load_buddy_vault(&self) -> SyncedBuddyVault {
        fs::read(self.dir.join(BUDDY_VAULT_FILE))
            .ok()
            .and_then(|b| SyncedBuddyVault::decode(b.as_slice()).ok())
            .unwrap_or_default()
    }

    /// Persists `SyncedBuddyVault` and updates the binary `buddy-signers` (`LBS1`) file.
    ///
    /// # Errors
    /// Returns an IO error if persistence fails.
    pub fn save_buddy_vault(&self, vault: &SyncedBuddyVault) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{BUDDY_VAULT_FILE}.tmp"));
        write_secret(&tmp, &vault.encode_to_vec())?;
        fs::rename(&tmp, self.dir.join(BUDDY_VAULT_FILE))?;
        crate::state_merge::write_buddy_signers_lbs1(&self.dir, vault)?;
        Ok(())
    }

    /// Loads cached `SyncedRuntimeState`.
    #[must_use]
    pub fn load_runtime_state(&self) -> SyncedRuntimeState {
        fs::read(self.dir.join(RUNTIME_STATE_FILE))
            .ok()
            .and_then(|b| SyncedRuntimeState::decode(b.as_slice()).ok())
            .unwrap_or_default()
    }

    /// Persists `SyncedRuntimeState`.
    ///
    /// # Errors
    /// Returns an IO error if persistence fails.
    pub fn save_runtime_state(&self, state: &SyncedRuntimeState) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{RUNTIME_STATE_FILE}.tmp"));
        fs::write(&tmp, state.encode_to_vec())?;
        fs::rename(&tmp, self.dir.join(RUNTIME_STATE_FILE))?;
        Ok(())
    }

    /// Loads cached `SyncedDayUsage`.
    #[must_use]
    pub fn load_day_usage(&self) -> SyncedDayUsage {
        fs::read(self.dir.join(DAY_USAGE_FILE))
            .ok()
            .and_then(|b| SyncedDayUsage::decode(b.as_slice()).ok())
            .unwrap_or_default()
    }

    /// Persists `SyncedDayUsage`.
    ///
    /// # Errors
    /// Returns an IO error if persistence fails.
    pub fn save_day_usage(&self, usage: &SyncedDayUsage) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{DAY_USAGE_FILE}.tmp"));
        fs::write(&tmp, usage.encode_to_vec())?;
        fs::rename(&tmp, self.dir.join(DAY_USAGE_FILE))?;
        Ok(())
    }

    /// Loads cached `SyncedDeviceApps` (installed app inventories across linked devices).
    #[must_use]
    pub fn load_device_apps(&self) -> SyncedDeviceApps {
        fs::read(self.dir.join(DEVICE_APPS_FILE))
            .ok()
            .and_then(|b| SyncedDeviceApps::decode(b.as_slice()).ok())
            .unwrap_or_default()
    }

    /// Persists `SyncedDeviceApps`.
    ///
    /// # Errors
    /// Returns an IO error if persistence fails.
    pub fn save_device_apps(&self, apps: &SyncedDeviceApps) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{DEVICE_APPS_FILE}.tmp"));
        fs::write(&tmp, apps.encode_to_vec())?;
        fs::rename(&tmp, self.dir.join(DEVICE_APPS_FILE))?;
        Ok(())
    }

    /// Loads cached `SyncedAccountProfile`.
    #[must_use]
    pub fn load_account_profile(&self) -> SyncedAccountProfile {
        fs::read(self.dir.join(ACCOUNT_PROFILE_FILE))
            .ok()
            .and_then(|b| SyncedAccountProfile::decode(b.as_slice()).ok())
            .unwrap_or_default()
    }

    /// Persists `SyncedAccountProfile`.
    ///
    /// # Errors
    /// Returns an IO error if persistence fails.
    pub fn save_account_profile(&self, profile: &SyncedAccountProfile) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{ACCOUNT_PROFILE_FILE}.tmp"));
        fs::write(&tmp, profile.encode_to_vec())?;
        fs::rename(&tmp, self.dir.join(ACCOUNT_PROFILE_FILE))?;
        Ok(())
    }

    /// Returns the user's custom device name if configured, otherwise `fallback`.
    #[must_use]
    pub fn effective_display_name(&self, fallback: &str) -> String {
        if let Ok(meta) = self.load_meta() {
            let custom = meta.custom_display_name.trim();
            if !custom.is_empty() {
                return custom.to_owned();
            }
            let saved = meta.display_name.trim();
            if !saved.is_empty() {
                return saved.to_owned();
            }
        }
        fallback.to_owned()
    }
}

fn read_32(path: &Path) -> Result<[u8; 32], StoreError> {
    let bytes = fs::read(path)?;
    bytes.try_into().map_err(|_| StoreError::InvalidKey)
}

#[must_use]
pub fn normalize_relay_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    if retired_tailnet_relay(&with_scheme) {
        return DEFAULT_RELAY_ADDR.to_owned();
    }
    with_scheme
}

/// Legacy tailnet CGNAT (`100.64.0.0/10`) relay addresses stored in older
/// `relay.addr` files are migrated automatically to [`DEFAULT_RELAY_ADDR`].
fn retired_tailnet_relay(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = rest
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

#[cfg(test)]
mod relay_addr_tests {
    use super::{DEFAULT_RELAY_ADDR, normalize_relay_url};

    #[test]
    fn public_relay_replaces_the_tailnet_address() {
        let legacy_ip = std::net::Ipv4Addr::new(100, 64, 0, 1);
        assert_eq!(
            normalize_relay_url(&format!("http://{legacy_ip}:8790")),
            DEFAULT_RELAY_ADDR
        );
        assert_eq!(
            normalize_relay_url(&format!("{legacy_ip}:8790")),
            DEFAULT_RELAY_ADDR
        );
        assert_eq!(
            normalize_relay_url("https://lockin.poplabs.dev"),
            "https://lockin.poplabs.dev"
        );
        assert_eq!(
            normalize_relay_url("127.0.0.1:8790"),
            "http://127.0.0.1:8790"
        );
    }
}
