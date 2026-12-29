//! `UniFFI` release manifest Ed25519 signature verification for Android self-updates.

use crate::CoreError;

/// Verifies a hex-encoded Ed25519 signature over `manifest_bytes` against `pubkey_hex`.
///
/// # Errors
/// Returns [`CoreError::Store`] if the public key is unconfigured/invalid or signature verification fails.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn verify_release_manifest(
    pubkey_hex: String,
    manifest_bytes: Vec<u8>,
    sig_hex: String,
) -> Result<(), CoreError> {
    lockin_crypto::verify_release_manifest(&pubkey_hex, &manifest_bytes, &sig_hex).map_err(|err| {
        CoreError::Store {
            reason: err.to_string(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_crypto::{generate_release_keypair, hex_encode, sign_release_manifest};

    #[test]
    fn ffi_verify_release_manifest_accepts_valid_and_rejects_tampered() {
        let (seed, pubkey) = generate_release_keypair();
        let pub_hex = hex_encode(&pubkey);
        let manifest = br#"{"schema":1,"version":"2.0.1","versionCode":5}"#.to_vec();
        let sig = hex_encode(&sign_release_manifest(&seed, &manifest));

        verify_release_manifest(pub_hex.clone(), manifest, sig.clone()).expect("valid");
        let tampered = br#"{"schema":1,"version":"2.0.9","versionCode":5}"#.to_vec();
        assert!(verify_release_manifest(pub_hex, tampered, sig).is_err());
    }
}
