use sha2::{Digest, Sha256};

use crate::error::CryptoError;
use crate::identity::{RelayKey, verify};

#[derive(Clone, Debug)]
pub struct LogLink {
    pub seq: u64,
    pub prev: [u8; 32],
    pub body: Vec<u8>,
    pub signature: [u8; 64],
    pub signer: [u8; 32],
}

#[must_use]
pub fn link_hash(seq: u64, prev: &[u8; 32], body: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"lockin-log-v1");
    hasher.update(seq.to_be_bytes());
    hasher.update(prev);
    hasher.update(body);
    let digest = hasher.finalize();
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&digest);
    hash
}

#[must_use]
pub fn sign_link(key: &RelayKey, seq: u64, prev: [u8; 32], body: &[u8]) -> LogLink {
    let hash = link_hash(seq, &prev, body);
    LogLink {
        seq,
        prev,
        body: body.to_vec(),
        signature: key.sign(&hash),
        signer: key.public_key(),
    }
}

/// # Errors
///
/// Returns [`CryptoError::Envelope`] when a link was dropped, rewritten, or signed by an unexpected key.
pub fn verify_chain(links: &[LogLink]) -> Result<(), CryptoError> {
    let Some(first) = links.first() else {
        return Ok(());
    };
    verify_chain_with_signer(links, &first.signer)
}

/// Like [`verify_chain`], and every link must be signed by `expected_signer`.
///
/// # Errors
///
/// Returns [`CryptoError::Envelope`] when a link was dropped or rewritten, or
/// [`CryptoError::Signature`] when a signer does not match.
pub fn verify_chain_with_signer(
    links: &[LogLink],
    expected_signer: &[u8; 32],
) -> Result<(), CryptoError> {
    let mut previous = [0u8; 32];
    for (index, link) in links.iter().enumerate() {
        let expected = u64::try_from(index)
            .map_err(|_| CryptoError::Envelope)?
            .saturating_add(1);
        if link.seq != expected || link.prev != previous {
            return Err(CryptoError::Envelope);
        }
        if link.signer != *expected_signer {
            return Err(CryptoError::Signature);
        }
        let hash = link_hash(link.seq, &link.prev, &link.body);
        verify(&link.signer, &hash, &link.signature)?;
        previous = hash;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{link_hash, sign_link, verify_chain, verify_chain_with_signer};
    use crate::error::CryptoError;
    use crate::identity::RelayKey;

    #[test]
    fn a_gap_or_a_rewritten_body_is_detected() {
        let key = RelayKey::generate();
        let first = sign_link(&key, 1, [0u8; 32], b"one");
        let second = sign_link(&key, 2, link_hash(1, &[0u8; 32], b"one"), b"two");
        let third = sign_link(&key, 3, link_hash(2, &second.prev, b"two"), b"three");
        assert!(verify_chain(&[first.clone(), second.clone(), third.clone()]).is_ok());
        assert!(verify_chain(&[first.clone(), third.clone()]).is_err());
        let mut rewritten = second.clone();
        rewritten.body = b"rewritten".to_vec();
        assert!(verify_chain(&[first, rewritten]).is_err());
    }

    #[test]
    fn verify_chain_rejects_sequence_gaps_and_non_monotonic_sequences() {
        let key = RelayKey::generate();
        let first = sign_link(&key, 1, [0u8; 32], b"link-1");
        let h1 = link_hash(1, &[0u8; 32], b"link-1");
        let second = sign_link(&key, 2, h1, b"link-2");
        let h2 = link_hash(2, &h1, b"link-2");
        let third = sign_link(&key, 3, h2, b"link-3");
        let h3 = link_hash(3, &h2, b"link-3");
        let fourth = sign_link(&key, 4, h3, b"link-4");

        // Valid 4-link chain
        assert!(
            verify_chain(&[first.clone(), second.clone(), third.clone(), fourth.clone()]).is_ok()
        );

        // 1. Gap: [1, 2, 4] (dropped link 3)
        let gap_at_3 = verify_chain(&[first.clone(), second.clone(), fourth.clone()]);
        assert_eq!(gap_at_3.unwrap_err(), CryptoError::Envelope);

        // 2. Gap: [1, 3] (dropped link 2)
        let gap_at_2 = verify_chain(&[first.clone(), third.clone()]);
        assert_eq!(gap_at_2.unwrap_err(), CryptoError::Envelope);

        // 3. Starting at seq 0: [0, 1]
        let zero_link = sign_link(&key, 0, [0u8; 32], b"zero");
        assert_eq!(
            verify_chain(&[zero_link]).unwrap_err(),
            CryptoError::Envelope
        );

        // 4. Duplicate sequence: [1, 1]
        let dup = sign_link(&key, 1, h1, b"link-1-dup");
        assert_eq!(
            verify_chain(&[first.clone(), dup]).unwrap_err(),
            CryptoError::Envelope
        );

        // 5. Out of order: [2, 1]
        assert_eq!(
            verify_chain(&[second.clone(), first.clone()]).unwrap_err(),
            CryptoError::Envelope
        );

        // 6. Empty chain is trivially valid
        assert!(verify_chain(&[]).is_ok());
    }

    #[test]
    fn verify_chain_rejects_altered_predecessor_hash() {
        let key = RelayKey::generate();
        let h0 = [0u8; 32];
        let first = sign_link(&key, 1, h0, b"root-entry");
        let h1 = link_hash(1, &h0, b"root-entry");

        // Non-zero prev on first link is rejected
        let bad_root = sign_link(&key, 1, [0xff; 32], b"root-entry");
        assert_eq!(
            verify_chain(&[bad_root]).unwrap_err(),
            CryptoError::Envelope
        );

        // Tamper with second link's prev hash (even with a valid signature over the tampered prev)
        let mut corrupted_h1 = h1;
        corrupted_h1[0] ^= 0x80;
        let second_with_corrupt_prev = sign_link(&key, 2, corrupted_h1, b"second-entry");
        assert_eq!(
            verify_chain(&[first.clone(), second_with_corrupt_prev]).unwrap_err(),
            CryptoError::Envelope
        );

        // Tamper with second link's prev field directly after signing
        let second_valid = sign_link(&key, 2, h1, b"second-entry");
        let mut second_tampered = second_valid.clone();
        second_tampered.prev[15] ^= 0x01;
        assert_eq!(
            verify_chain(&[first, second_tampered]).unwrap_err(),
            CryptoError::Envelope
        );
    }

    #[test]
    fn verify_chain_rejects_rogue_signer_keys_and_signature_tamper() {
        let legitimate_key = RelayKey::generate();
        let rogue_key = RelayKey::generate();

        let h0 = [0u8; 32];
        let first = sign_link(&legitimate_key, 1, h0, b"entry-1");
        let h1 = link_hash(1, &h0, b"entry-1");

        // 1. Rogue signer signs link 2, but sets signer to legitimate public key
        let h2 = link_hash(2, &h1, b"entry-2");
        let rogue_sig = rogue_key.sign(&h2);
        let forged_link = super::LogLink {
            seq: 2,
            prev: h1,
            body: b"entry-2".to_vec(),
            signature: rogue_sig,
            signer: legitimate_key.public_key(),
        };
        assert_eq!(
            verify_chain(&[first.clone(), forged_link]).unwrap_err(),
            CryptoError::Signature
        );

        // 2. Corrupted signature on legitimate link
        let second = sign_link(&legitimate_key, 2, h1, b"entry-2");
        let mut corrupted_sig = second.clone();
        corrupted_sig.signature[0] ^= 0x01;
        assert_eq!(
            verify_chain(&[first.clone(), corrupted_sig]).unwrap_err(),
            CryptoError::Signature
        );

        // 3. Signer public key swapped on legitimate link
        let mut swapped_signer = second;
        swapped_signer.signer = rogue_key.public_key();
        assert_eq!(
            verify_chain(&[first, swapped_signer]).unwrap_err(),
            CryptoError::Signature
        );
    }

    #[test]
    fn verify_chain_rejects_a_second_signer_and_honors_the_expected_key() {
        let first_key = RelayKey::generate();
        let second_key = RelayKey::generate();
        let first = sign_link(&first_key, 1, [0u8; 32], b"one");
        let second = sign_link(&second_key, 2, link_hash(1, &[0u8; 32], b"one"), b"two");
        assert_eq!(
            verify_chain(&[first.clone(), second.clone()]).unwrap_err(),
            CryptoError::Signature
        );
        assert!(
            verify_chain_with_signer(std::slice::from_ref(&first), &first_key.public_key()).is_ok()
        );
        assert_eq!(
            verify_chain_with_signer(&[first], &second_key.public_key()).unwrap_err(),
            CryptoError::Signature
        );
        let _ = second;
    }
}
