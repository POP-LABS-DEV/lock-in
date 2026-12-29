//! Zero-knowledge Base32 recovery key and passphrase-encrypted offline backup archive (`LKB1`).
//!
//! A recovery key is 32 random bytes plus a 2-byte SHA-256 checksum encoded in Crockford Base32
//! (`LK1-XXXXX-...`, 11 groups of 5 characters). From that single secret we derive two isolated
//! subkeys via HKDF-SHA256:
//! 1. An Ed25519 authentication keypair (`recovery_auth_key`): only the public key is registered on
//!    `lockin-relay`, allowing zero-device proof-of-possession re-entry into an existing account.
//! 2. An XChaCha20-Poly1305 wrapping key (`recovery_wrap_key`): seals `account.key` + `account_id`
//!    into an opaque `LKR1` blob stored on the relay so key rotation never invalidates the key.

use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::CryptoError;
use crate::identity::{RelayKey, random_bytes};
use crate::kdf::hkdf32;
use crate::password::hash_password;

/// Prefix for formatted Crockford Base32 recovery keys.
pub const RECOVERY_KEY_PREFIX: &str = "LK1";
/// Binary header for relay-stored wrapped recovery blobs.
pub const RECOVERY_BLOB_MAGIC: &[u8; 4] = b"LKR1";
/// Binary header for offline passphrase-encrypted `.lockinbackup` archives.
pub const OFFLINE_BACKUP_MAGIC: &[u8; 4] = b"LKB1";

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECKSUM_DOMAIN: &[u8] = b"lockin-recovery-chk-v1";
const HKDF_SALT: &[u8] = b"lockin-recovery-v1";
const AUTH_INFO: &[u8] = b"auth-ed25519";
const WRAP_INFO: &[u8] = b"wrap-aead";

/// Generates a fresh 256-bit recovery secret.
#[must_use]
pub fn generate_recovery_secret() -> [u8; 32] {
    random_bytes()
}

/// Computes lowercase hex SHA-256 of arbitrary bytes (used for synced avatar deduplication).
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    crate::identity::hex_encode(&digest)
}

/// Formats a 32-byte recovery secret as grouped Crockford Base32 with a 2-byte checksum.
///
/// Output shape: `LK1-XXXXX-XXXXX-...` (11 groups of 5 characters = 55 Base32 chars).
#[must_use]
pub fn format_recovery_key(secret: &[u8; 32]) -> String {
    let checksum = recovery_checksum(secret);
    let mut raw = [0u8; 34];
    raw[..32].copy_from_slice(secret);
    raw[32..34].copy_from_slice(&checksum);

    let encoded = encode_crockford(&raw);
    let mut out = String::with_capacity(RECOVERY_KEY_PREFIX.len() + 11 * 6);
    out.push_str(RECOVERY_KEY_PREFIX);
    for chunk in encoded.as_bytes().chunks(5) {
        out.push('-');
        if let Ok(s) = std::str::from_utf8(chunk) {
            out.push_str(s);
        }
    }
    out
}

/// Parses and validates a Crockford Base32 recovery key, verifying its 2-byte checksum.
///
/// Ignores whitespace and hyphens, accepts lowercase, and normalizes Crockford aliases
/// (`I`/`L` -> `1`, `O` -> `0`).
///
/// # Errors
/// Returns [`CryptoError::Key`] when the prefix, alphabet, length, or checksum is invalid.
pub fn parse_recovery_key(text: &str) -> Result<[u8; 32], CryptoError> {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let body = cleaned
        .strip_prefix(RECOVERY_KEY_PREFIX)
        .ok_or(CryptoError::Key)?;
    if body.len() != 55 {
        return Err(CryptoError::Key);
    }
    let decoded = decode_crockford(body, 34)?;
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&decoded[..32]);
    let expected = recovery_checksum(&secret);
    if !bool::from(decoded[32..34].ct_eq(&expected)) {
        return Err(CryptoError::Key);
    }
    Ok(secret)
}

/// Deterministically derives the Ed25519 recovery authentication keypair from `secret`.
///
/// # Errors
/// Returns [`CryptoError::Key`] if HKDF expansion fails.
pub fn derive_recovery_auth_key(secret: &[u8; 32]) -> Result<RelayKey, CryptoError> {
    let seed = hkdf32(secret, HKDF_SALT, AUTH_INFO)?;
    Ok(RelayKey::from_seed(&seed))
}

/// Deterministically derives the 32-byte XChaCha20-Poly1305 key used to wrap the relay recovery blob.
///
/// # Errors
/// Returns [`CryptoError::Key`] if HKDF expansion fails.
pub fn derive_recovery_wrap_key(secret: &[u8; 32]) -> Result<[u8; 32], CryptoError> {
    hkdf32(secret, HKDF_SALT, WRAP_INFO)
}

/// Seals `plaintext` (typically JSON or protobuf carrying `account_id`, `account.key`, `key_epoch`)
/// into an `LKR1` blob encrypted under the recovery secret's wrap key.
///
/// # Errors
/// Returns [`CryptoError::Key`] or [`CryptoError::Envelope`] on encryption failure.
pub fn wrap_recovery_blob(secret: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let key = derive_recovery_wrap_key(secret)?;
    let nonce = random_bytes::<24>();
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    let ciphertext = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: RECOVERY_BLOB_MAGIC,
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let mut out = Vec::with_capacity(4 + 24 + ciphertext.len());
    out.extend_from_slice(RECOVERY_BLOB_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Opens an `LKR1` recovery blob using `secret`.
///
/// # Errors
/// Returns [`CryptoError::Envelope`] if the header, length, or AEAD tag fails verification.
pub fn unwrap_recovery_blob(secret: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if blob.len() < 4 + 24 + 16 || &blob[..4] != RECOVERY_BLOB_MAGIC {
        return Err(CryptoError::Envelope);
    }
    let key = derive_recovery_wrap_key(secret)?;
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&blob[4..28]);
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &blob[28..],
                aad: RECOVERY_BLOB_MAGIC,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

/// Encrypts an offline backup payload into the self-contained `LKB1` format using Argon2id + XChaCha20-Poly1305.
///
/// Format: `b"LKB1" || salt(16) || nonce(24) || ciphertext+tag`.
///
/// # Errors
/// Returns [`CryptoError::Password`] if the passphrase is empty or Argon2id fails,
/// or [`CryptoError::Envelope`] if AEAD sealing fails.
pub fn seal_offline_backup(passphrase: &str, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if passphrase.is_empty() {
        return Err(CryptoError::Password);
    }
    let salt = random_bytes::<16>();
    let nonce = random_bytes::<24>();
    let key = hash_password(passphrase.as_bytes(), &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    let mut aad = Vec::with_capacity(4 + 16);
    aad.extend_from_slice(OFFLINE_BACKUP_MAGIC);
    aad.extend_from_slice(&salt);
    let ciphertext = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let mut out = Vec::with_capacity(4 + 16 + 24 + ciphertext.len());
    out.extend_from_slice(OFFLINE_BACKUP_MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypts an `LKB1` offline backup archive with `passphrase`.
///
/// # Errors
/// Returns [`CryptoError::Password`] for an empty passphrase, or [`CryptoError::Envelope`]
/// when the archive header is wrong, truncated, tampered, or the passphrase does not match.
pub fn open_offline_backup(passphrase: &str, archive: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if passphrase.is_empty() {
        return Err(CryptoError::Password);
    }
    if archive.len() < 4 + 16 + 24 + 16 || &archive[..4] != OFFLINE_BACKUP_MAGIC {
        return Err(CryptoError::Envelope);
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&archive[4..20]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&archive[20..44]);
    let key = hash_password(passphrase.as_bytes(), &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    let mut aad = Vec::with_capacity(4 + 16);
    aad.extend_from_slice(OFFLINE_BACKUP_MAGIC);
    aad.extend_from_slice(&salt);
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &archive[44..],
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

fn recovery_checksum(secret: &[u8; 32]) -> [u8; 2] {
    let mut hasher = Sha256::new();
    hasher.update(CHECKSUM_DOMAIN);
    hasher.update(secret);
    let digest = hasher.finalize();
    [digest[0], digest[1]]
}

fn encode_crockford(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let idx = ((buffer >> bits) & 0x1f) as usize;
            out.push(CROCKFORD[idx] as char);
        }
    }
    if bits > 0 {
        let idx = ((buffer << (5 - bits)) & 0x1f) as usize;
        out.push(CROCKFORD[idx] as char);
    }
    out
}

fn decode_crockford(text: &str, expected_len: usize) -> Result<Vec<u8>, CryptoError> {
    let mut out = Vec::with_capacity(expected_len);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for b in text.bytes() {
        let val = match b {
            b'0' | b'O' => 0u32,
            b'1' | b'I' | b'L' => 1,
            b'2'..=b'9' => u32::from(b - b'0'),
            b'A'..=b'H' => u32::from(b - b'A') + 10,
            b'J'..=b'K' => u32::from(b - b'J') + 18,
            b'M'..=b'N' => u32::from(b - b'M') + 20,
            b'P'..=b'T' => u32::from(b - b'P') + 22,
            b'V'..=b'Z' => u32::from(b - b'V') + 27,
            _ => return Err(CryptoError::Key),
        };
        buffer = (buffer << 5) | val;
        bits += 5;
        while bits >= 8 {
            bits -= 8;
            #[allow(clippy::cast_possible_truncation)]
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    // Any remaining padding bits must be zero.
    if bits > 0 && (buffer & ((1u32 << bits) - 1)) != 0 {
        return Err(CryptoError::Key);
    }
    if out.len() != expected_len {
        return Err(CryptoError::Key);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_key_round_trips_and_normalizes_crockford_aliases() {
        let secret = generate_recovery_secret();
        let formatted = format_recovery_key(&secret);
        assert!(formatted.starts_with("LK1-"));
        assert_eq!(formatted.split('-').count(), 12);
        assert_eq!(parse_recovery_key(&formatted).unwrap(), secret);

        // Lowercase, spaces, and Crockford alias substitutions in the body still decode cleanly.
        let body = &formatted[RECOVERY_KEY_PREFIX.len()..];
        let sloppy = format!(
            "lk1{}",
            body.to_lowercase()
                .replace('-', " ")
                .replace('0', "o")
                .replace('1', "l")
        );
        assert_eq!(parse_recovery_key(&sloppy).unwrap(), secret);
    }

    #[test]
    fn recovery_key_rejects_typo_and_wrong_prefix() {
        let secret = [0x42u8; 32];
        let formatted = format_recovery_key(&secret);
        let mut chars: Vec<char> = formatted.chars().collect();
        let last = chars.len() - 1;
        chars[last] = if chars[last] == 'A' { 'B' } else { 'A' };
        let mutated: String = chars.into_iter().collect();
        assert_eq!(parse_recovery_key(&mutated), Err(CryptoError::Key));

        let wrong_prefix = formatted.replacen("LK1", "LK2", 1);
        assert_eq!(parse_recovery_key(&wrong_prefix), Err(CryptoError::Key));
    }

    #[test]
    fn recovery_auth_and_wrap_subkeys_are_isolated_and_round_trip() {
        let secret = generate_recovery_secret();
        let auth_a = derive_recovery_auth_key(&secret).unwrap();
        let auth_b = derive_recovery_auth_key(&secret).unwrap();
        assert_eq!(auth_a.public_key(), auth_b.public_key());
        assert_ne!(
            auth_a.public_key(),
            derive_recovery_wrap_key(&secret).unwrap()
        );

        let payload = br#"{"account_id":"acct-1","account_key":"deadbeef"}"#;
        let wrapped = wrap_recovery_blob(&secret, payload).unwrap();
        assert!(wrapped.starts_with(RECOVERY_BLOB_MAGIC));
        assert_eq!(unwrap_recovery_blob(&secret, &wrapped).unwrap(), payload);

        let wrong = generate_recovery_secret();
        assert_eq!(
            unwrap_recovery_blob(&wrong, &wrapped),
            Err(CryptoError::Envelope)
        );
    }

    #[test]
    fn offline_backup_seals_and_fails_closed_on_wrong_passphrase_or_tamper() {
        let data = b"serialized AccountBackupArchive bytes";
        let archive = seal_offline_backup("correct horse battery staple", data).unwrap();
        assert!(archive.starts_with(OFFLINE_BACKUP_MAGIC));
        assert_eq!(
            open_offline_backup("correct horse battery staple", &archive).unwrap(),
            data
        );
        assert_eq!(
            open_offline_backup("wrong passphrase", &archive),
            Err(CryptoError::Envelope)
        );
        assert_eq!(seal_offline_backup("", data), Err(CryptoError::Password));
        let mut tampered = archive.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert_eq!(
            open_offline_backup("correct horse battery staple", &tampered),
            Err(CryptoError::Envelope)
        );
    }
}
