//! Unified canonical device identity (one Ed25519 + X25519 identity per device).
//!
//! Used across relay sync, buddy messaging, tamper logs, and `WireGuard` tunnel signatures.
//! Reads legacy `buddy/ed25519.seed` or `device-ed25519.seed` seamlessly during migration.

use std::fs;
use std::path::Path;

use lockin_crypto::x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use lockin_crypto::zeroize::{Zeroize, Zeroizing};
use lockin_crypto::{RelayKey, device_id, random_bytes, write_secret};

pub const ED25519_FILE: &str = "device-ed25519.seed";
pub const X25519_FILE: &str = "device-x25519.seed";
pub const PUBLIC_KEY_FILE: &str = "device_public_key";

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("crypto error: {0}")]
    Crypto(#[from] lockin_crypto::CryptoError),
    #[error("invalid key length")]
    InvalidKey,
}

/// Canonical per-device cryptographic identity.
pub struct DeviceIdentity {
    pub ed25519: RelayKey,
    pub x25519_secret: Zeroizing<[u8; 32]>,
    pub x25519_public: [u8; 32],
    pub device_id: String,
}

impl DeviceIdentity {
    /// Loads the unified identity from `state_dir`, migrating legacy seeds if present,
    /// or generating and persisting a fresh pair with `0600` permissions.
    ///
    /// # Errors
    /// Returns an error if key files exist with invalid sizes or cannot be written.
    pub fn load_or_create(state_dir: &Path) -> Result<Self, IdentityError> {
        fs::create_dir_all(state_dir)?;

        let ed_path = state_dir.join(ED25519_FILE);
        let legacy_buddy_ed = state_dir.join("buddy").join("ed25519.seed");
        let ed25519 = if ed_path.exists() {
            RelayKey::load(&ed_path)?
        } else if legacy_buddy_ed.exists() {
            let key = RelayKey::load(&legacy_buddy_ed)?;
            key.store(&ed_path)?;
            key
        } else {
            let key = RelayKey::generate();
            key.store(&ed_path)?;
            key
        };

        let x_path = state_dir.join(X25519_FILE);
        let legacy_buddy_x = state_dir.join("buddy").join("x25519.secret");
        let x25519_secret = if x_path.exists() {
            read_32(&x_path)?
        } else if legacy_buddy_x.exists() {
            let secret = read_32(&legacy_buddy_x)?;
            write_secret(&x_path, &secret)?;
            secret
        } else {
            let secret = random_bytes::<32>();
            write_secret(&x_path, &secret)?;
            secret
        };

        let mut secret = x25519_secret;
        let x_pub = X25519Public::from(&X25519Secret::from(secret)).to_bytes();
        let wrapped = Zeroizing::new(secret);
        secret.zeroize();
        let ed_pub = ed25519.public_key();
        // Keep `device_public_key` up to date for lockin-netlinux WireGuard signature checks.
        let pub_path = state_dir.join(PUBLIC_KEY_FILE);
        if fs::read(&pub_path).ok().as_deref() != Some(ed_pub.as_slice()) {
            let _ = fs::write(&pub_path, ed_pub);
        }

        let id = device_id(&ed_pub);
        Ok(Self {
            ed25519,
            x25519_secret: wrapped,
            x25519_public: x_pub,
            device_id: id,
        })
    }

    #[must_use]
    pub fn ed25519_public(&self) -> [u8; 32] {
        self.ed25519.public_key()
    }

    #[must_use]
    pub fn x25519_static(&self) -> X25519Secret {
        X25519Secret::from(*self.x25519_secret)
    }

    /// Replaces persisted identity keys (used when completing an account migration/restore).
    ///
    /// # Errors
    /// Returns an error if the files cannot be written securely.
    pub fn store_keys(
        state_dir: &Path,
        ed_seed: &[u8; 32],
        x_secret: &[u8; 32],
    ) -> Result<Self, IdentityError> {
        fs::create_dir_all(state_dir)?;
        let ed = RelayKey::from_seed(ed_seed);
        ed.store(&state_dir.join(ED25519_FILE))?;
        write_secret(&state_dir.join(X25519_FILE), x_secret)?;
        let x_pub = X25519Public::from(&X25519Secret::from(*x_secret)).to_bytes();
        let ed_pub = ed.public_key();
        let _ = fs::write(state_dir.join(PUBLIC_KEY_FILE), ed_pub);
        let id = device_id(&ed_pub);
        Ok(Self {
            ed25519: ed,
            x25519_secret: Zeroizing::new(*x_secret),
            x25519_public: x_pub,
            device_id: id,
        })
    }
}

fn read_32(path: &Path) -> Result<[u8; 32], IdentityError> {
    let mut bytes = fs::read(path)?;
    let parsed: Result<[u8; 32], _> = bytes.as_slice().try_into();
    bytes.zeroize();
    parsed.map_err(|_| IdentityError::InvalidKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_reloads_stable_identity() {
        let tag = u64::from_le_bytes(random_bytes::<8>());
        let dir = std::env::temp_dir().join(format!("lockin-runtime-id-{tag:016x}"));
        let first = DeviceIdentity::load_or_create(&dir).expect("create");
        let second = DeviceIdentity::load_or_create(&dir).expect("reload");
        assert_eq!(first.device_id, second.device_id);
        assert_eq!(first.ed25519_public(), second.ed25519_public());
        assert_eq!(first.x25519_public, second.x25519_public);
        assert_eq!(
            fs::read(dir.join(PUBLIC_KEY_FILE)).expect("pub"),
            first.ed25519_public()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_buddy_seed() {
        let tag = u64::from_le_bytes(random_bytes::<8>());
        let dir = std::env::temp_dir().join(format!("lockin-runtime-mig-{tag:016x}"));
        let legacy = RelayKey::generate();
        legacy
            .store(&dir.join("buddy").join("ed25519.seed"))
            .expect("seed");
        let loaded = DeviceIdentity::load_or_create(&dir).expect("migrate");
        assert_eq!(loaded.ed25519_public(), legacy.public_key());
        assert!(dir.join(ED25519_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
