use argon2::Argon2;
use subtle::ConstantTimeEq;

use crate::error::CryptoError;

/// Argon2id with the crate default parameters (19 MiB, 2 passes, 1 lane, 32-byte tag).
///
/// # Errors
///
/// Returns [`CryptoError::Password`] when the password cannot be hashed.
pub fn hash_password(password: &[u8], salt: &[u8; 16]) -> Result<[u8; 32], CryptoError> {
    let mut out = [0u8; 32];
    Argon2::default()
        .hash_password_into(password, salt, &mut out)
        .map_err(|_| CryptoError::Password)?;
    Ok(out)
}

#[must_use]
pub fn password_matches(password: &[u8], salt: &[u8; 16], expected: &[u8; 32]) -> bool {
    hash_password(password, salt).is_ok_and(|got| bool::from(got.ct_eq(expected)))
}

#[cfg(test)]
mod tests {
    use super::{hash_password, password_matches};

    #[test]
    fn the_same_password_matches_and_a_different_one_does_not() {
        let salt = [6u8; 16];
        let hashed = hash_password(b"phrase", &salt).unwrap();
        assert!(password_matches(b"phrase", &salt, &hashed));
        assert!(!password_matches(b"other", &salt, &hashed));
    }
}
