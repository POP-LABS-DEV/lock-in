//! Hardware-backed protected pass storage vault.
//!
//! Enforces encrypted, authenticated pass runtime envelopes with monotonic sequence
//! rollback defense and fail-closed tampering rejection.

use std::path::Path;

use lockin_crypto::chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};

use crate::CoreError;

pub const MAGIC: &[u8; 4] = b"LPV1";
pub const VERSION: u8 = 1;
pub const HEADER_LEN: usize = 4 + 1 + 8 + 24; // magic (4) + version (1) + seq (8) + nonce (24) = 37
pub const TAG_LEN: usize = 16;
pub const MIN_SEALED_LEN: usize = HEADER_LEN + TAG_LEN; // 53 bytes
pub const SEQ_FILE_NAME: &str = "pass_store.seq";

#[must_use]
pub fn construct_aad(seq: u64, files_dir: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(b"LPV1:".len() + 8 + files_dir.len());
    aad.extend_from_slice(b"LPV1:");
    aad.extend_from_slice(&seq.to_be_bytes());
    aad.extend_from_slice(files_dir.as_bytes());
    aad
}

/// Derives the pass-store key from the device seed when no key was supplied.
///
/// # Errors
/// Returns an error when the device seed cannot be read or created.
pub fn derive_fallback_key(files_dir: &str) -> Result<[u8; 32], CoreError> {
    let seed = crate::tamper_log::ensure_device_seed(files_dir.to_owned())?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    ctx.update(b"lockin-pass-store-vault-v1:");
    ctx.update(&seed);
    let digest = ctx.finish();
    let mut key = [0u8; 32];
    key.copy_from_slice(digest.as_ref());
    Ok(key)
}

/// Uses `key` when it is present, and the device-seed key when it is empty.
///
/// # Errors
/// Returns an error when an empty key cannot be derived from the device seed.
pub fn resolve_key(files_dir: &str, key: &[u8]) -> Result<[u8; 32], CoreError> {
    if key.is_empty() {
        derive_fallback_key(files_dir)
    } else if key.len() == 32 {
        let mut k = [0u8; 32];
        k.copy_from_slice(key);
        Ok(k)
    } else {
        let digest = ring::digest::digest(&ring::digest::SHA256, key);
        let mut k = [0u8; 32];
        k.copy_from_slice(digest.as_ref());
        Ok(k)
    }
}

/// Reads the stored pass-store sequence. A missing file is sequence 0.
///
/// # Errors
/// Returns an error when the sequence file is the wrong size or cannot be read.
pub fn read_stored_seq(files_dir: &str) -> Result<u64, CoreError> {
    let path = Path::new(files_dir).join(SEQ_FILE_NAME);
    match std::fs::read(&path) {
        Ok(bytes) => {
            if bytes.len() == 8 {
                let mut buf = [0u8; 8];
                buf.copy_from_slice(&bytes);
                Ok(u64::from_be_bytes(buf))
            } else {
                Err(CoreError::Transition {
                    reason: "tampered_pass_store".into(),
                })
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

/// Writes the pass-store sequence.
///
/// # Errors
/// Returns an error when the directory or the sequence file cannot be written.
pub fn write_stored_seq(files_dir: &str, seq: u64) -> Result<(), CoreError> {
    let dir = Path::new(files_dir);
    if !dir.exists() {
        std::fs::create_dir_all(dir).map_err(|err| CoreError::Store {
            reason: err.to_string(),
        })?;
    }
    let path = dir.join(SEQ_FILE_NAME);
    let tmp = dir.join(format!("{SEQ_FILE_NAME}.tmp.{}", std::process::id()));
    std::fs::write(&tmp, seq.to_be_bytes()).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    std::fs::rename(&tmp, &path).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    Ok(())
}

/// Seals raw bytes into an authenticated pass vault envelope with monotonic sequence bump.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] if encryption or sequence fails.
/// Returns [`CoreError::Store`] if disk state cannot be saved.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_store_seal(
    files_dir: String,
    raw_bytes: Vec<u8>,
    key: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let resolved_key = resolve_key(&files_dir, &key)?;
    let current_seq = read_stored_seq(&files_dir)?;
    let new_seq = current_seq
        .checked_add(1)
        .ok_or_else(|| CoreError::Transition {
            reason: "sequence_overflow".into(),
        })?;

    let nonce = lockin_crypto::random_bytes::<24>();
    let aad = construct_aad(new_seq, &files_dir);

    let cipher =
        XChaCha20Poly1305::new_from_slice(&resolved_key).map_err(|_| CoreError::Transition {
            reason: "tampered_pass_store".into(),
        })?;

    let encrypted = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: &raw_bytes,
                aad: &aad,
            },
        )
        .map_err(|_| CoreError::Transition {
            reason: "tampered_pass_store".into(),
        })?;

    write_stored_seq(&files_dir, new_seq)?;

    let mut sealed = Vec::with_capacity(HEADER_LEN + encrypted.len());
    sealed.extend_from_slice(MAGIC);
    sealed.push(VERSION);
    sealed.extend_from_slice(&new_seq.to_be_bytes());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&encrypted);

    Ok(sealed)
}

/// Unseals an authenticated pass vault envelope, enforcing rollback defense and tamper checking.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `rollback_detected` if seq is older than stored.
/// Returns [`CoreError::Transition`] with `tampered_pass_store` on bit flips, bad auth, or bad format.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_store_unseal(
    files_dir: String,
    sealed_bytes: Vec<u8>,
    key: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    if sealed_bytes.len() < MIN_SEALED_LEN {
        return Err(CoreError::Transition {
            reason: "tampered_pass_store".into(),
        });
    }

    if &sealed_bytes[0..4] != MAGIC || sealed_bytes[4] != VERSION {
        return Err(CoreError::Transition {
            reason: "tampered_pass_store".into(),
        });
    }

    let mut seq_bytes = [0u8; 8];
    seq_bytes.copy_from_slice(&sealed_bytes[5..13]);
    let seq = u64::from_be_bytes(seq_bytes);

    let stored_seq = read_stored_seq(&files_dir)?;
    if seq < stored_seq {
        return Err(CoreError::Transition {
            reason: "rollback_detected".into(),
        });
    }

    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&sealed_bytes[13..37]);

    let ciphertext = &sealed_bytes[37..];
    let aad = construct_aad(seq, &files_dir);
    let resolved_key = resolve_key(&files_dir, &key)?;

    let cipher =
        XChaCha20Poly1305::new_from_slice(&resolved_key).map_err(|_| CoreError::Transition {
            reason: "tampered_pass_store".into(),
        })?;

    let plaintext = cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| CoreError::Transition {
            reason: "tampered_pass_store".into(),
        })?;

    if seq > stored_seq {
        write_stored_seq(&files_dir, seq)?;
    }

    Ok(plaintext)
}

/// Reads current monotonic sequence counter for the pass store in `files_dir`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Transition`] if the file is invalid.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn pass_store_get_seq(files_dir: String) -> Result<u64, CoreError> {
    read_stored_seq(&files_dir)
}
