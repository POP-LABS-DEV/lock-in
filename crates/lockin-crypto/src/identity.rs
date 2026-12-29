use core::fmt;
use std::fs;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::error::CryptoError;

/// Relay or admin signing key. The seed stays in this process.
pub struct RelayKey {
    signing: SigningKey,
}

impl fmt::Debug for RelayKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RelayKey")
    }
}

impl RelayKey {
    #[must_use]
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut seed);
        Self::from_seed(&seed)
    }

    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(seed),
        }
    }

    /// # Errors
    ///
    /// Returns [`CryptoError::Key`] when the file is missing or not 32 bytes.
    pub fn load(path: &Path) -> Result<Self, CryptoError> {
        let bytes = fs::read(path).map_err(|_| CryptoError::Key)?;
        let seed: [u8; 32] = bytes.try_into().map_err(|_| CryptoError::Key)?;
        Ok(Self::from_seed(&seed))
    }

    /// # Errors
    ///
    /// Returns [`CryptoError::Key`] when the file cannot be created.
    pub fn store(&self, path: &Path) -> Result<(), CryptoError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| CryptoError::Key)?;
        }
        write_secret(path, &self.seed())
    }

    #[must_use]
    pub fn seed(&self) -> [u8; 32] {
        self.signing.to_bytes()
    }

    #[must_use]
    pub fn public_key(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }
}

/// # Errors
///
/// Returns [`CryptoError::Key`] when the directory cannot be created or the file cannot be written.
pub fn write_secret(path: &Path, bytes: &[u8]) -> Result<(), CryptoError> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|_| CryptoError::Key)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| CryptoError::Key)?;
    file.write_all(bytes).map_err(|_| CryptoError::Key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|_| CryptoError::Key)?;
    }
    Ok(())
}

/// # Errors
///
/// Returns [`CryptoError::Signature`] or [`CryptoError::Key`] when the key or signature is the wrong length,
/// or the signature does not match.
pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> Result<(), CryptoError> {
    let public: [u8; 32] = public.try_into().map_err(|_| CryptoError::Key)?;
    let signature = Signature::from_slice(signature).map_err(|_| CryptoError::Signature)?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| CryptoError::Key)?;
    key.verify_strict(message, &signature)
        .map_err(|_| CryptoError::Signature)
}

/// Device id is the lowercase base32 of the first 16 bytes of `SHA-256(ed25519 public key)`.
#[must_use]
pub fn device_id(ed25519_public: &[u8; 32]) -> String {
    let digest = Sha256::digest(ed25519_public);
    data_encoding::BASE32_NOPAD
        .encode(&digest[..16])
        .to_ascii_lowercase()
}

#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

/// # Errors
///
/// Returns [`CryptoError::Key`] when the text is not 32 bytes of hex.
pub fn hex_decode_32(text: &str) -> Result<[u8; 32], CryptoError> {
    let bytes = data_encoding::HEXLOWER
        .decode(text.trim().as_bytes())
        .map_err(|_| CryptoError::Key)?;
    bytes.try_into().map_err(|_| CryptoError::Key)
}

/// # Errors
///
/// Returns [`CryptoError::Key`] when the text is not 48 bytes of hex.
pub fn hex_decode_48(text: &str) -> Result<[u8; 48], CryptoError> {
    let bytes = data_encoding::HEXLOWER
        .decode(text.trim().as_bytes())
        .map_err(|_| CryptoError::Key)?;
    bytes.try_into().map_err(|_| CryptoError::Key)
}

/// Bytes a device signs for a pairing invite. The relay stores the signature and does not check it.
#[must_use]
pub fn invite_message(token: &str, code: &str, ed25519: &[u8; 32], x25519: &[u8; 32]) -> Vec<u8> {
    let mut message = b"lockin-invite-v2\n".to_vec();
    message.extend_from_slice(token.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(code.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(hex_encode(ed25519).as_bytes());
    message.push(b'\n');
    message.extend_from_slice(hex_encode(x25519).as_bytes());
    message
}

#[must_use]
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes
}

#[cfg(test)]
mod tests {
    use super::{RelayKey, device_id, verify};

    #[test]
    fn a_signature_verifies_and_a_different_message_does_not() {
        let key = RelayKey::from_seed(&[7u8; 32]);
        let signature = key.sign(b"link");
        assert!(verify(&key.public_key(), b"link", &signature).is_ok());
        assert!(verify(&key.public_key(), b"other", &signature).is_err());
    }

    #[test]
    fn device_id_is_stable() {
        let key = RelayKey::from_seed(&[9u8; 32]);
        let id = device_id(&key.public_key());
        assert_eq!(id, device_id(&key.public_key()));
        assert!(id.chars().all(|ch| ch.is_ascii_alphanumeric()));
        assert_eq!(id.len(), 26);
    }
}
