//! Domain-separated Ed25519 signing and verification for Lock-In release manifests,
//! SHA-256 asset verification, and strict `SemVer` comparison.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::identity::hex_encode;

/// Domain separation prefix prepended before signing/verifying `release.json`.
pub const RELEASE_SIG_DOMAIN: &[u8] = b"lockin-release-v1\0";

#[derive(Debug, thiserror::Error)]
pub enum ReleaseSigError {
    #[error("release public key is not configured")]
    UnconfiguredPubkey,
    #[error("invalid hex encoding: {0}")]
    InvalidHex(String),
    #[error("invalid Ed25519 public key")]
    InvalidPubkey,
    #[error("invalid Ed25519 signature")]
    InvalidSignature,
    #[error("release manifest signature verification failed")]
    VerificationFailed,
    #[error("invalid semver '{0}'")]
    InvalidSemver(String),
    #[error("sha256 mismatch: expected {expected}, got {actual}")]
    Sha256Mismatch { expected: String, actual: String },
    #[error("io error: {0}")]
    Io(#[from] io::Error),
}

/// Strips `#` comments and whitespace from a key/signature text payload.
#[must_use]
pub fn strip_key_text(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join("")
}

fn decode_hex_fixed<const N: usize>(raw: &str, label: &str) -> Result<[u8; N], ReleaseSigError> {
    let cleaned = strip_key_text(raw);
    if cleaned.len() != N * 2 {
        return Err(ReleaseSigError::InvalidHex(format!(
            "{label} must be {} hex chars, got {}",
            N * 2,
            cleaned.len()
        )));
    }
    let mut out = [0u8; N];
    let (chunks, _) = cleaned.as_bytes().as_chunks::<2>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let pair = std::str::from_utf8(chunk)
            .map_err(|_| ReleaseSigError::InvalidHex(format!("{label} is not ASCII hex")))?;
        out[idx] = u8::from_str_radix(pair, 16)
            .map_err(|_| ReleaseSigError::InvalidHex(format!("{label} contains non-hex chars")))?;
    }
    Ok(out)
}

/// Parses a 64-hex-char Ed25519 public key (ignoring `#` comment lines and whitespace).
pub fn parse_pubkey_hex(raw: &str) -> Result<[u8; 32], ReleaseSigError> {
    let cleaned = strip_key_text(raw);
    if cleaned.is_empty() {
        return Err(ReleaseSigError::UnconfiguredPubkey);
    }
    decode_hex_fixed::<32>(&cleaned, "pubkey")
}

/// Parses a 64-hex-char Ed25519 private seed (ignoring `#` comment lines and whitespace).
pub fn parse_seed_hex(raw: &str) -> Result<[u8; 32], ReleaseSigError> {
    decode_hex_fixed::<32>(raw, "seed")
}

/// Generates a fresh Ed25519 `(seed, public_key)` pair for signing release manifests.
#[must_use]
pub fn generate_release_keypair() -> ([u8; 32], [u8; 32]) {
    let mut seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut seed);
    let signing = SigningKey::from_bytes(&seed);
    (seed, signing.verifying_key().to_bytes())
}

/// Derives the 32-byte Ed25519 public key from a 32-byte private seed.
#[must_use]
pub fn pubkey_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

fn framed_message(manifest_bytes: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(RELEASE_SIG_DOMAIN.len() + manifest_bytes.len());
    framed.extend_from_slice(RELEASE_SIG_DOMAIN);
    framed.extend_from_slice(manifest_bytes);
    framed
}

/// Signs `manifest_bytes` with `seed` under [`RELEASE_SIG_DOMAIN`].
#[must_use]
pub fn sign_release_manifest(seed: &[u8; 32], manifest_bytes: &[u8]) -> [u8; 64] {
    let signing = SigningKey::from_bytes(seed);
    let framed = framed_message(manifest_bytes);
    signing.sign(&framed).to_bytes()
}

/// Verifies a hex-encoded Ed25519 signature over `manifest_bytes` under [`RELEASE_SIG_DOMAIN`].
pub fn verify_release_manifest(
    pubkey_hex: &str,
    manifest_bytes: &[u8],
    sig_hex: &str,
) -> Result<(), ReleaseSigError> {
    let pubkey_bytes = parse_pubkey_hex(pubkey_hex)?;
    let sig_bytes = decode_hex_fixed::<64>(sig_hex, "signature")
        .map_err(|_| ReleaseSigError::InvalidSignature)?;
    let verifying =
        VerifyingKey::from_bytes(&pubkey_bytes).map_err(|_| ReleaseSigError::InvalidPubkey)?;
    let signature = Signature::from_bytes(&sig_bytes);
    let framed = framed_message(manifest_bytes);
    verifying
        .verify_strict(&framed, &signature)
        .map_err(|_| ReleaseSigError::VerificationFailed)
}

/// Streams a file and returns its lowercase SHA-256 hex digest.
pub fn sha256_file_hex(path: &Path) -> Result<String, ReleaseSigError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Verifies a file's SHA-256 digest against `expected_hex` in constant time.
pub fn verify_sha256_file(path: &Path, expected_hex: &str) -> Result<String, ReleaseSigError> {
    let expected = decode_hex_fixed::<32>(expected_hex, "sha256")?;
    let expected_norm = hex_encode(&expected);
    let actual = sha256_file_hex(path)?;
    if bool::from(actual.as_bytes().ct_eq(expected_norm.as_bytes())) {
        Ok(actual)
    } else {
        Err(ReleaseSigError::Sha256Mismatch {
            expected: expected_norm,
            actual,
        })
    }
}

/// Parses a strict `MAJOR.MINOR.PATCH` version string (allowing optional leading `v`
/// and optional `+build` metadata or `-pkgrel` suffix stripped when matching Arch `pkgver-pkgrel`).
pub fn parse_semver(raw: &str) -> Result<(u64, u64, u64), ReleaseSigError> {
    let trimmed = raw.trim();
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let core = without_v.split('+').next().unwrap_or(without_v);
    let mut parts = core.split('.');
    let Some(maj) = parts.next() else {
        return Err(ReleaseSigError::InvalidSemver(raw.to_owned()));
    };
    let Some(min) = parts.next() else {
        return Err(ReleaseSigError::InvalidSemver(raw.to_owned()));
    };
    let Some(pat) = parts.next() else {
        return Err(ReleaseSigError::InvalidSemver(raw.to_owned()));
    };
    if parts.next().is_some() {
        return Err(ReleaseSigError::InvalidSemver(raw.to_owned()));
    }
    let parse_num = |part: &str| -> Result<u64, ReleaseSigError> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ReleaseSigError::InvalidSemver(raw.to_owned()));
        }
        part.parse::<u64>()
            .map_err(|_| ReleaseSigError::InvalidSemver(raw.to_owned()))
    };
    Ok((parse_num(maj)?, parse_num(min)?, parse_num(pat)?))
}

/// Compares two strict `SemVer` strings (`a` vs `b`).
pub fn compare_semver(a: &str, b: &str) -> Result<Ordering, ReleaseSigError> {
    Ok(parse_semver(a)?.cmp(&parse_semver(b)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_and_verify_roundtrip() {
        let (seed, pubkey) = generate_release_keypair();
        let pub_hex = hex_encode(&pubkey);
        let manifest = br#"{"schema":1,"version":"2.0.1","versionCode":5}"#;
        let sig = sign_release_manifest(&seed, manifest);
        let sig_hex = hex_encode(&sig);

        verify_release_manifest(&pub_hex, manifest, &sig_hex).expect("valid signature");

        // Comments & whitespace in pubkey file are tolerated.
        let commented = format!("# comment\n  {pub_hex}  \n");
        verify_release_manifest(&commented, manifest, &sig_hex).expect("commented pubkey");

        // Tampered manifest fails.
        let tampered = br#"{"schema":1,"version":"2.0.2","versionCode":5}"#;
        assert!(matches!(
            verify_release_manifest(&pub_hex, tampered, &sig_hex),
            Err(ReleaseSigError::VerificationFailed)
        ));

        // Wrong pubkey fails.
        let (_, other_pub) = generate_release_keypair();
        assert!(matches!(
            verify_release_manifest(&hex_encode(&other_pub), manifest, &sig_hex),
            Err(ReleaseSigError::VerificationFailed)
        ));
    }

    #[test]
    fn unconfigured_pubkey_returns_clear_error() {
        let err = verify_release_manifest("# placeholder\n", b"{}", "00").expect_err("must fail");
        assert!(matches!(err, ReleaseSigError::UnconfiguredPubkey));
    }

    #[test]
    fn sha256_file_verification_checks_exact_match() {
        let dir = std::env::temp_dir().join(format!("lockin-sig-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("payload.bin");
        std::fs::write(&file, b"lock-in-release-payload").expect("write");

        let digest = sha256_file_hex(&file).expect("digest");
        verify_sha256_file(&file, &digest.to_uppercase()).expect("case-insensitive hex");

        let wrong = "0".repeat(64);
        assert!(matches!(
            verify_sha256_file(&file, &wrong),
            Err(ReleaseSigError::Sha256Mismatch { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn semver_ordering_and_validation() {
        assert_eq!(compare_semver("2.0.1", "2.0.0").unwrap(), Ordering::Greater);
        assert_eq!(
            compare_semver("v2.1.0+12", "2.0.99").unwrap(),
            Ordering::Greater
        );
        assert_eq!(compare_semver("2.0.0", "2.0.0+4").unwrap(), Ordering::Equal);
        assert_eq!(compare_semver("1.9.9", "2.0.0").unwrap(), Ordering::Less);
        assert!(parse_semver("2.0").is_err());
        assert!(parse_semver("2.0.0-alpha").is_err());
        assert!(parse_semver("not-a-version").is_err());
    }
}
