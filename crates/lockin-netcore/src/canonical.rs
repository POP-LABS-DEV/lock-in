//! Signed bytes for an imported tunnel.
//!
//! The device key signs the SHA-256 of the canonical encoding of `WireGuardConfig`.
//! Display name, tunnel id, and import time are not covered. Ed25519 is over those 32
//! digest bytes. HMAC is not used.
//!
//! Encoding, version byte `1`, big-endian lengths:
//! private key, addresses, DNS names, MTU (`i32`), then each peer's public key,
//! preshared key, endpoint, allowed IPs, and persistent keepalive (`i32`).
//! Each byte string and text string is a `u16` length plus its bytes. Lists keep
//! their stored order and are prefixed with a `u16` count.

use lockin_proto::network::v1::{TunnelSignature, WireGuardConfig, WireGuardPeer};
use ring::digest;
use ring::signature::{ED25519, UnparsedPublicKey};

use crate::error::{Error, Result};

/// Canonical bytes covered by [`config_sha256`].
///
/// # Errors
///
/// [`Error::BadConfig`] when a string or list does not fit in a `u16` length.
pub fn canonical_config(config: &WireGuardConfig) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(256);
    out.push(1);
    push_bytes(&mut out, &config.private_key)?;
    push_strings(&mut out, &config.addresses)?;
    push_strings(&mut out, &config.dns)?;
    out.extend_from_slice(&config.mtu.to_be_bytes());
    push_count(&mut out, config.peers.len())?;
    for peer in &config.peers {
        push_peer(&mut out, peer)?;
    }
    Ok(out)
}

/// SHA-256 of [`canonical_config`]. Ed25519 signs these 32 bytes.
///
/// # Errors
///
/// [`Error::BadConfig`] when the canonical encoding does not fit.
pub fn config_sha256(config: &WireGuardConfig) -> Result<[u8; 32]> {
    let bytes = canonical_config(config)?;
    let digest = digest::digest(&digest::SHA256, &bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    Ok(out)
}

pub(crate) fn verify_config(
    device_public_key: &[u8; 32],
    config: &WireGuardConfig,
    signature: &TunnelSignature,
) -> Result<()> {
    if signature.device_public_key.as_slice() != device_public_key.as_slice() {
        return Err(Error::BadSignature);
    }
    let digest = config_sha256(config)?;
    if signature.config_sha256.as_slice() != digest.as_slice() {
        return Err(Error::BadSignature);
    }
    let key = UnparsedPublicKey::new(&ED25519, device_public_key.as_slice());
    key.verify(&digest, &signature.signature)
        .map_err(|_| Error::BadSignature)
}

fn push_peer(out: &mut Vec<u8>, peer: &WireGuardPeer) -> Result<()> {
    push_bytes(out, &peer.public_key)?;
    push_bytes(out, &peer.preshared_key)?;
    push_str(out, &peer.endpoint)?;
    push_strings(out, &peer.allowed_ips)?;
    out.extend_from_slice(&peer.persistent_keepalive_seconds.to_be_bytes());
    Ok(())
}

fn push_strings(out: &mut Vec<u8>, values: &[String]) -> Result<()> {
    push_count(out, values.len())?;
    for value in values {
        push_str(out, value)?;
    }
    Ok(())
}

fn push_str(out: &mut Vec<u8>, value: &str) -> Result<()> {
    push_bytes(out, value.as_bytes())
}

fn push_bytes(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    push_count(out, value.len())?;
    out.extend_from_slice(value);
    Ok(())
}

fn push_count(out: &mut Vec<u8>, len: usize) -> Result<()> {
    let len = u16::try_from(len).map_err(|_| Error::BadConfig)?;
    out.extend_from_slice(&len.to_be_bytes());
    Ok(())
}
