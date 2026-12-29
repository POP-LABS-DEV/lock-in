//! Seal a blocked-request log so a copied file stays unreadable without the key.
//!
//! The developer public key is compiled in. The matching private key stays off
//! the device. A separate local key lets the same device restore its own list.

use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::CryptoError;
use crate::identity::random_bytes;

const MAGIC: &[u8; 4] = b"LBL1";
const LOCAL_MAGIC: &[u8; 4] = b"LBL0";
const DEV_AAD: &[u8] = b"lockin-blocked-log-v1";
const LOCAL_AAD: &[u8] = b"lockin-blocked-log-local-v1";

/// Developer X25519 public key. The private half is not in this tree.
pub const BLOCKED_LOG_PUBLIC: [u8; 32] = [
    0x3c, 0x29, 0x98, 0x45, 0xf3, 0x68, 0xf6, 0x57, 0x4d, 0x98, 0x5b, 0x09, 0x89, 0xaf, 0x9e, 0xc7,
    0xdc, 0xf1, 0xc5, 0xe4, 0x3e, 0x41, 0xc3, 0xbb, 0x0d, 0x4f, 0xf8, 0xe1, 0xfb, 0x00, 0xfa, 0x40,
];

/// Seal `plaintext` to [`BLOCKED_LOG_PUBLIC`].
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when encryption fails.
pub fn seal_blocked_log(plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    seal_blocked_log_to(&BLOCKED_LOG_PUBLIC, plaintext)
}

/// Seal `plaintext` to `recipient`.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when encryption fails.
pub fn seal_blocked_log_to(recipient: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let ephemeral = StaticSecret::from(random_bytes());
    let eph_pub = PublicKey::from(&ephemeral).to_bytes();
    let shared = ephemeral.diffie_hellman(&PublicKey::from(*recipient));
    if shared.as_bytes() == &[0u8; 32] {
        return Err(CryptoError::Key);
    }
    let key = agree_key(shared.as_bytes(), &eph_pub, recipient);
    let nonce = random_bytes::<24>();
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    let encrypted = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: DEV_AAD,
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let mut out = Vec::with_capacity(4 + 32 + 24 + encrypted.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&eph_pub);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypted);
    Ok(out)
}

/// Open a developer-sealed blocked log.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when the blob is truncated, the magic is wrong, or the key does not match.
pub fn open_blocked_log(secret: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if blob.len() < 4 + 32 + 24 + 16 || blob.get(..4) != Some(MAGIC) {
        return Err(CryptoError::Envelope);
    }
    let eph_pub: [u8; 32] = blob[4..36].try_into().map_err(|_| CryptoError::Envelope)?;
    let nonce: [u8; 24] = blob[36..60].try_into().map_err(|_| CryptoError::Envelope)?;
    let secret = StaticSecret::from(*secret);
    let public = PublicKey::from(&secret).to_bytes();
    let shared = secret.diffie_hellman(&PublicKey::from(eph_pub));
    if shared.as_bytes() == &[0u8; 32] {
        return Err(CryptoError::Key);
    }
    let key = agree_key(shared.as_bytes(), &eph_pub, &public);
    let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| CryptoError::Key)?;
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &blob[60..],
                aad: DEV_AAD,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

/// Seal `plaintext` with a device-local key so this device can restore the list.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when encryption fails.
pub fn seal_blocked_log_local(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let nonce = random_bytes::<24>();
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    let encrypted = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: LOCAL_AAD,
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let mut out = Vec::with_capacity(4 + 24 + encrypted.len());
    out.extend_from_slice(LOCAL_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypted);
    Ok(out)
}

/// Open a device-local sealed blocked log.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when the blob is truncated, the magic is wrong, or the key does not match.
pub fn open_blocked_log_local(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if blob.len() < 4 + 24 + 16 || blob.get(..4) != Some(LOCAL_MAGIC) {
        return Err(CryptoError::Envelope);
    }
    let nonce: [u8; 24] = blob[4..28].try_into().map_err(|_| CryptoError::Envelope)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &blob[28..],
                aad: LOCAL_AAD,
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

/// Read a 32-byte X25519 secret from a raw file or an OpenSSL PKCS#8 PEM.
///
/// # Errors
///
/// Returns [`CryptoError::Key`] when the bytes are not a usable secret.
pub fn blocked_log_secret(bytes: &[u8]) -> Result<[u8; 32], CryptoError> {
    if bytes.len() == 32 {
        return bytes.try_into().map_err(|_| CryptoError::Key);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| CryptoError::Key)?;
    let body: String = text
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let der = data_encoding::BASE64
        .decode(body.as_bytes())
        .map_err(|_| CryptoError::Key)?;
    if der.len() < 32 {
        return Err(CryptoError::Key);
    }
    der[der.len() - 32..]
        .try_into()
        .map_err(|_| CryptoError::Key)
}

fn agree_key(shared: &[u8; 32], eph_pub: &[u8; 32], recipient: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(DEV_AAD);
    hasher.update(shared);
    hasher.update(eph_pub);
    hasher.update(recipient);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_developer_seal_opens_only_with_the_matching_secret() {
        let secret = StaticSecret::from(random_bytes());
        let public = PublicKey::from(&secret).to_bytes();
        let sealed = seal_blocked_log_to(&public, b"api.production.wealthsimple.com").unwrap();
        assert!(!sealed.windows(12).any(|window| window == b"wealthsimple"));
        assert_eq!(
            open_blocked_log(&secret.to_bytes(), &sealed).unwrap(),
            b"api.production.wealthsimple.com"
        );
        let other = StaticSecret::from(random_bytes());
        assert!(open_blocked_log(&other.to_bytes(), &sealed).is_err());
    }

    #[test]
    fn a_local_seal_opens_only_with_the_same_key() {
        let key = [9u8; 32];
        let sealed = seal_blocked_log_local(&key, b"youtubei.googleapis.com").unwrap();
        assert_eq!(
            open_blocked_log_local(&key, &sealed).unwrap(),
            b"youtubei.googleapis.com"
        );
        assert!(open_blocked_log_local(&[8u8; 32], &sealed).is_err());
    }

    #[test]
    fn a_raw_or_pem_secret_loads() {
        let raw = [3u8; 32];
        assert_eq!(blocked_log_secret(&raw).unwrap(), raw);
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            data_encoding::BASE64.encode(&[0u8; 16].into_iter().chain(raw).collect::<Vec<_>>())
        );
        assert_eq!(blocked_log_secret(pem.as_bytes()).unwrap(), raw);
    }
}
