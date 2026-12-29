use chacha20poly1305::{
    XChaCha20Poly1305,
    aead::{Aead, KeyInit, Payload},
};

use crate::error::CryptoError;
use crate::identity::random_bytes;

/// Seal a short relay field (a push token or an emergency reason) under the database key.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when encryption fails.
pub fn seal_field(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let nonce = random_bytes::<24>();
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    let encrypted = cipher
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plaintext,
                aad: b"lockin-field-v1",
            },
        )
        .map_err(|_| CryptoError::Envelope)?;
    let mut out = Vec::with_capacity(24 + encrypted.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&encrypted);
    Ok(out)
}

/// # Errors
///
/// Returns [`CryptoError::Envelope`] when the blob is too short or the key is wrong.
pub fn open_field(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if blob.len() < 24 {
        return Err(CryptoError::Envelope);
    }
    let nonce: [u8; 24] = blob[..24].try_into().map_err(|_| CryptoError::Envelope)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| CryptoError::Key)?;
    cipher
        .decrypt(
            (&nonce).into(),
            Payload {
                msg: &blob[24..],
                aad: b"lockin-field-v1",
            },
        )
        .map_err(|_| CryptoError::Envelope)
}

#[cfg(test)]
mod tests {
    use super::{open_field, seal_field};

    #[test]
    fn a_field_opens_with_the_same_key_only() {
        let key = [3u8; 32];
        let sealed = seal_field(&key, b"push-token").unwrap();
        assert_eq!(open_field(&key, &sealed).unwrap(), b"push-token");
        assert!(open_field(&[4u8; 32], &sealed).is_err());
    }
}
