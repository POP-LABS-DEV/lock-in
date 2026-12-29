//! SHA-256 of an NFC tag payload. The payload itself is not stored.

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// SHA-256 of the whole NFC payload, version byte included.
///
/// The copy is checked with [`subtle::ConstantTimeEq`] so a torn digest is not returned.
#[must_use]
pub fn nfc_tag_hash(payload: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(payload);
    let mut hash = [0u8; 32];
    hash.copy_from_slice(digest.as_slice());
    if !bool::from(hash.as_slice().ct_eq(digest.as_slice())) {
        return [0u8; 32];
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::nfc_tag_hash;

    fn sample(version: u8) -> Vec<u8> {
        let mut payload = vec![version];
        payload.extend_from_slice(&[4u8; 32]);
        payload
    }

    #[test]
    fn the_same_payload_hashes_equal() {
        let payload = sample(0x01);
        assert_eq!(nfc_tag_hash(&payload), nfc_tag_hash(&payload));
    }

    #[test]
    fn a_flipped_version_byte_does_not() {
        let payload = sample(0x01);
        let flipped = sample(0x02);
        assert_ne!(nfc_tag_hash(&payload), nfc_tag_hash(&flipped));
    }
}
