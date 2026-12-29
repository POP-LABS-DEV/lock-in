//! A QR unlock key. The phone shows the text once. The device stores the SHA-256 only.

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// Text prefix on a QR payload. This is not an https URL.
pub const QR_PREFIX: &str = "lockin:qr:v1:";

/// A freshly drawn key. `text` is what the QR encodes. `key_hash` is what the device stores.
pub struct MintedQrKey {
    pub text: String,
    pub key_hash: [u8; 32],
}

/// Draws 32 bytes and returns the display text plus SHA-256 of those bytes.
#[must_use]
pub fn mint_qr_key() -> MintedQrKey {
    let key: [u8; 32] = crate::random_bytes();
    let key_hash = sha256(&key);
    let text = format!("{QR_PREFIX}{}", data_encoding::BASE64URL_NOPAD.encode(&key));
    MintedQrKey { text, key_hash }
}

/// SHA-256 of the key inside `payload`.
///
/// `None` for a wrong prefix, padding, bad base64, or a key whose length is not 32.
#[must_use]
pub fn qr_payload_digest(payload: &str) -> Option<[u8; 32]> {
    let encoded = payload.strip_prefix(QR_PREFIX)?;
    if encoded.is_empty() {
        return None;
    }
    let key = data_encoding::BASE64URL_NOPAD
        .decode(encoded.as_bytes())
        .ok()?;
    if key.len() != 32 {
        return None;
    }
    Some(sha256(&key))
}

/// Constant-time compare of two 32-byte digests. A different length does not match.
#[must_use]
pub fn qr_digest_matches(stored: &[u8], digest: &[u8]) -> bool {
    if stored.len() != 32 || digest.len() != 32 {
        return false;
    }
    bool::from(stored.ct_eq(digest))
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&Sha256::digest(bytes));
    out
}

#[cfg(test)]
mod tests {
    use super::{QR_PREFIX, mint_qr_key, qr_digest_matches, qr_payload_digest};

    #[test]
    fn a_minted_key_round_trips_through_the_payload() {
        let minted = mint_qr_key();
        assert!(minted.text.starts_with(QR_PREFIX));
        assert!(!minted.text.contains('='));
        let digest = qr_payload_digest(&minted.text).expect("digest");
        assert!(qr_digest_matches(&minted.key_hash, &digest));
        assert!(!minted.text[QR_PREFIX.len()..].contains("://"));
    }

    #[test]
    fn a_wrong_prefix_is_not_a_key() {
        let minted = mint_qr_key();
        let body = minted.text.trim_start_matches(QR_PREFIX);
        assert!(qr_payload_digest(&format!("https://lockin.example/{body}")).is_none());
        assert!(qr_payload_digest(&format!("lockin:nfc:v1:{body}")).is_none());
    }

    #[test]
    fn bad_base64_is_not_a_key() {
        assert!(qr_payload_digest("lockin:qr:v1:!!!!").is_none());
        assert!(qr_payload_digest("lockin:qr:v1:").is_none());
    }

    #[test]
    fn a_key_that_is_not_32_bytes_is_rejected() {
        let short = data_encoding::BASE64URL_NOPAD.encode(&[7u8; 16]);
        assert!(qr_payload_digest(&format!("lockin:qr:v1:{short}")).is_none());
        let padded = data_encoding::BASE64URL.encode(&[8u8; 32]);
        assert!(padded.ends_with('='));
        assert!(qr_payload_digest(&format!("lockin:qr:v1:{padded}")).is_none());
    }

    #[test]
    fn a_different_key_does_not_match() {
        let first = mint_qr_key();
        let second = mint_qr_key();
        let digest = qr_payload_digest(&second.text).expect("digest");
        assert!(!qr_digest_matches(&first.key_hash, &digest));
    }
}
