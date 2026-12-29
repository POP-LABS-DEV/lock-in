//! Domain-separated Ed25519 proof messages for device enrollment and session refresh.

use tonic::Status;

pub(crate) const SESSION_CHALLENGE: &[u8] = b"lockin-session-challenge-v1\0";
pub(crate) const JOIN_CREATE: &[u8] = b"lockin-join-create-v1\0";
pub(crate) const LINK_DEVICE: &[u8] = b"lockin-link-device-v1\0";
pub(crate) const RECOVERY_CHALLENGE: &[u8] = b"lockin-recovery-challenge-v1\0";
pub(crate) const RECOVER_DEVICE: &[u8] = b"lockin-recover-device-v1\0";

pub(crate) fn session_challenge_message(device_id: &str, nonce: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(SESSION_CHALLENGE.len() + device_id.len() + nonce.len());
    msg.extend_from_slice(SESSION_CHALLENGE);
    msg.extend_from_slice(device_id.as_bytes());
    msg.extend_from_slice(nonce);
    msg
}

pub(crate) fn join_create_message(ed: &[u8; 32], x: &[u8; 32]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(JOIN_CREATE.len() + 64);
    msg.extend_from_slice(JOIN_CREATE);
    msg.extend_from_slice(ed);
    msg.extend_from_slice(x);
    msg
}

pub(crate) fn link_device_message(code: &str, ed: &[u8; 32], x: &[u8; 32]) -> Vec<u8> {
    let code = code.trim().as_bytes();
    let mut msg = Vec::with_capacity(LINK_DEVICE.len() + code.len() + 64);
    msg.extend_from_slice(LINK_DEVICE);
    msg.extend_from_slice(code);
    msg.extend_from_slice(ed);
    msg.extend_from_slice(x);
    msg
}

pub(crate) fn recovery_challenge_message(recovery_pub: &[u8; 32], nonce: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(RECOVERY_CHALLENGE.len() + 32 + nonce.len());
    msg.extend_from_slice(RECOVERY_CHALLENGE);
    msg.extend_from_slice(recovery_pub);
    msg.extend_from_slice(nonce);
    msg
}

pub(crate) fn recover_device_message(
    nonce: &[u8],
    recovery_pub: &[u8; 32],
    ed: &[u8; 32],
    x: &[u8; 32],
) -> Vec<u8> {
    let mut msg = Vec::with_capacity(RECOVER_DEVICE.len() + nonce.len() + 96);
    msg.extend_from_slice(RECOVER_DEVICE);
    msg.extend_from_slice(nonce);
    msg.extend_from_slice(recovery_pub);
    msg.extend_from_slice(ed);
    msg.extend_from_slice(x);
    msg
}

pub(crate) fn require_nonce32(nonce: &[u8]) -> Result<(), Status> {
    if nonce.len() == 32 {
        Ok(())
    } else {
        Err(Status::unauthenticated("proof"))
    }
}
