//! Hardware-backed Android Keystore credential signing callback hooks.

use ring::signature::KeyPair;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum KeystoreError {
    #[error("keystore key not found: {0}")]
    KeyNotFound(String),
    #[error("keystore signing failed: {0}")]
    SigningFailed(String),
    #[error("unsupported signing algorithm: {0}")]
    UnsupportedAlgorithm(String),
    #[error("invalid key format: {0}")]
    InvalidKeyFormat(String),
    #[error("signature verification failed")]
    VerificationFailed,
}

/// Hardware-backed private key signing callback hook.
///
/// Implemented by the Android platform layer (via JNI/UniFFI) using `java.security.KeyStore`.
/// Allows TLS client certificate authentication without exposing private key bytes into
/// userspace or native heap memory.
pub trait KeystoreSigner: Send + Sync {
    /// Produces a cryptographic signature over `data` using the hardware-backed private key.
    /// `algorithm` specifies the signature scheme, e.g. "SHA256withRSA" or "SHA256withECDSA".
    fn sign(&self, algorithm: &str, data: &[u8]) -> Result<Vec<u8>, KeystoreError>;

    /// Returns the DER-encoded SubjectPublicKeyInfo of the hardware key.
    fn public_key_der(&self) -> Vec<u8>;

    /// Returns the DER-encoded X.509 certificate chain.
    fn certificate_chain_der(&self) -> Vec<Vec<u8>>;

    /// Key alias in the Android Keystore.
    fn key_alias(&self) -> &str;
}

/// Software-backed mock signer for tests.
pub struct MockKeystoreSigner {
    alias: String,
    pub_key: Vec<u8>,
    cert_chain: Vec<Vec<u8>>,
    key_pair: ring::signature::Ed25519KeyPair,
}

impl MockKeystoreSigner {
    pub fn new(alias: &str) -> Self {
        let rng = ring::rand::SystemRandom::new();
        let pkcs8_bytes =
            ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("generate Ed25519 PKCS8");
        let key_pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8_bytes.as_ref()).expect("valid PKCS8");
        let pub_key = key_pair.public_key().as_ref().to_vec();

        Self {
            alias: alias.to_string(),
            pub_key: pub_key.clone(),
            cert_chain: vec![pub_key],
            key_pair,
        }
    }
}

impl KeystoreSigner for MockKeystoreSigner {
    fn sign(&self, algorithm: &str, data: &[u8]) -> Result<Vec<u8>, KeystoreError> {
        if algorithm != "ED25519" && algorithm != "SHA256withECDSA" {
            // In mock we accept ED25519
            return Err(KeystoreError::UnsupportedAlgorithm(algorithm.to_string()));
        }
        let sig = self.key_pair.sign(data);
        Ok(sig.as_ref().to_vec())
    }

    fn public_key_der(&self) -> Vec<u8> {
        self.pub_key.clone()
    }

    fn certificate_chain_der(&self) -> Vec<Vec<u8>> {
        self.cert_chain.clone()
    }

    fn key_alias(&self) -> &str {
        &self.alias
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mock_keystore_signer_signing_and_verification() {
        let signer = MockKeystoreSigner::new("test-key-alias");
        assert_eq!(signer.key_alias(), "test-key-alias");

        let msg = b"OpenVPN Handshake CertificateVerify Digest";
        let sig = signer.sign("ED25519", msg).expect("sign succeeds");
        assert_eq!(sig.len(), 64);

        let pub_key = signer.public_key_der();
        let peer_pub = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pub_key);
        peer_pub.verify(msg, &sig).expect("signature verified");
    }

    #[test]
    fn test_unsupported_algorithm_returns_error() {
        let signer = MockKeystoreSigner::new("test-key-alias");
        assert_eq!(
            signer.sign("UNKNOWN_ALGO", b"test").unwrap_err(),
            KeystoreError::UnsupportedAlgorithm("UNKNOWN_ALGO".to_string())
        );
    }
}
