use crate::error::CryptoError;

const TRAFFIC: usize = 256;
const BUNDLE_FLOOR: usize = 4096;

/// Pad ciphertext to the next 256-byte bucket. Layout is `be16(len) || ciphertext || 0x00*`.
///
/// # Errors
///
/// Returns [`CryptoError::Padding`] when the ciphertext is longer than 65535 bytes.
pub fn pad_traffic(ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if ciphertext.len() > u16::MAX as usize {
        return Err(CryptoError::Padding);
    }
    let need = 2 + ciphertext.len();
    let size = need.div_ceil(TRAFFIC) * TRAFFIC;
    let mut out = vec![0u8; size];
    let len = u16::try_from(ciphertext.len()).map_err(|_| CryptoError::Padding)?;
    out[..2].copy_from_slice(&len.to_be_bytes());
    out[2..2 + ciphertext.len()].copy_from_slice(ciphertext);
    Ok(out)
}

/// # Errors
///
/// Returns [`CryptoError::Padding`] when the bucket is not well formed.
pub fn unpad_traffic(padded: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if padded.is_empty() || !padded.len().is_multiple_of(TRAFFIC) {
        return Err(CryptoError::Padding);
    }
    let len = u16::from_be_bytes([padded[0], padded[1]]) as usize;
    if 2 + len > padded.len() {
        return Err(CryptoError::Padding);
    }
    if padded[2 + len..].iter().any(|byte| *byte != 0) {
        return Err(CryptoError::Padding);
    }
    Ok(padded[2..2 + len].to_vec())
}

/// Pad a self-sync bundle to the next power of two, at least 4 KiB.
/// Layout is `be32(len) || ciphertext || 0x00*`.
///
/// # Errors
///
/// Returns [`CryptoError::Padding`] when the ciphertext does not fit in a `u32`, or the pad would overflow.
pub fn pad_bundle(ciphertext: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let need = 4usize
        .checked_add(ciphertext.len())
        .ok_or(CryptoError::Padding)?;
    let mut size = BUNDLE_FLOOR;
    while size < need {
        size = size.checked_mul(2).ok_or(CryptoError::Padding)?;
    }
    let mut out = vec![0u8; size];
    let len = u32::try_from(ciphertext.len()).map_err(|_| CryptoError::Padding)?;
    out[..4].copy_from_slice(&len.to_be_bytes());
    out[4..4 + ciphertext.len()].copy_from_slice(ciphertext);
    Ok(out)
}

/// # Errors
///
/// Returns [`CryptoError::Padding`] when the bucket is not a power of two at least 4 KiB, or the pad bytes are not zero.
pub fn unpad_bundle(padded: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if padded.len() < BUNDLE_FLOOR || !padded.len().is_power_of_two() {
        return Err(CryptoError::Padding);
    }
    let len = u32::from_be_bytes([padded[0], padded[1], padded[2], padded[3]]) as usize;
    if 4 + len > padded.len() {
        return Err(CryptoError::Padding);
    }
    if padded[4 + len..].iter().any(|byte| *byte != 0) {
        return Err(CryptoError::Padding);
    }
    Ok(padded[4..4 + len].to_vec())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{pad_bundle, pad_traffic, unpad_bundle, unpad_traffic};

    proptest! {
        #[test]
        fn traffic_round_trip(ciphertext in proptest::collection::vec(any::<u8>(), 0..4000)) {
            let padded = pad_traffic(&ciphertext).unwrap();
            prop_assert!(padded.len().is_multiple_of(256));
            prop_assert_eq!(unpad_traffic(&padded).unwrap(), ciphertext);
        }
    }

    #[test]
    fn bundle_round_trip_is_at_least_4k() {
        let padded = pad_bundle(b"bundle").unwrap();
        assert_eq!(padded.len(), 4096);
        assert_eq!(unpad_bundle(&padded).unwrap(), b"bundle");
    }

    #[test]
    fn a_nonzero_pad_byte_is_rejected() {
        let mut padded = pad_traffic(b"hi").unwrap();
        let last = padded.len() - 1;
        padded[last] = 1;
        assert!(unpad_traffic(&padded).is_err());
    }
}
