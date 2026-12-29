use hkdf::Hkdf;
use sha2::Sha256;

use crate::error::CryptoError;

/// # Errors
///
/// Returns [`CryptoError::Key`] when the output length is rejected. 32 bytes is accepted.
pub fn hkdf32(ikm: &[u8], salt: &[u8], info: &[u8]) -> Result<[u8; 32], CryptoError> {
    let salt = if salt.is_empty() { None } else { Some(salt) };
    let hkdf = Hkdf::<Sha256>::new(salt, ikm);
    let mut out = [0u8; 32];
    hkdf.expand(info, &mut out).map_err(|_| CryptoError::Key)?;
    Ok(out)
}
