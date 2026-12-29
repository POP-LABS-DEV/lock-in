//! Domain-separated Ed25519 proof messages shared with the relay.

use crate::client::ClientError;

pub const SESSION_CHALLENGE: &[u8] = b"lockin-session-challenge-v1\0";
pub const JOIN_CREATE: &[u8] = b"lockin-join-create-v1\0";
pub const LINK_DEVICE: &[u8] = b"lockin-link-device-v1\0";
pub const RECOVERY_CHALLENGE: &[u8] = b"lockin-recovery-challenge-v1\0";
pub const RECOVER_DEVICE: &[u8] = b"lockin-recover-device-v1\0";

#[must_use]
pub fn session_challenge_message(device_id: &str, nonce: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(SESSION_CHALLENGE.len() + device_id.len() + nonce.len());
    msg.extend_from_slice(SESSION_CHALLENGE);
    msg.extend_from_slice(device_id.as_bytes());
    msg.extend_from_slice(nonce);
    msg
}

#[must_use]
pub fn join_create_message(ed: &[u8; 32], x: &[u8; 32]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(JOIN_CREATE.len() + 64);
    msg.extend_from_slice(JOIN_CREATE);
    msg.extend_from_slice(ed);
    msg.extend_from_slice(x);
    msg
}

#[must_use]
pub fn link_device_message(code: &str, ed: &[u8; 32], x: &[u8; 32]) -> Vec<u8> {
    let code = code.trim().as_bytes();
    let mut msg = Vec::with_capacity(LINK_DEVICE.len() + code.len() + 64);
    msg.extend_from_slice(LINK_DEVICE);
    msg.extend_from_slice(code);
    msg.extend_from_slice(ed);
    msg.extend_from_slice(x);
    msg
}

#[must_use]
pub fn recovery_challenge_message(recovery_pub: &[u8; 32], nonce: &[u8]) -> Vec<u8> {
    let mut msg = Vec::with_capacity(RECOVERY_CHALLENGE.len() + 32 + nonce.len());
    msg.extend_from_slice(RECOVERY_CHALLENGE);
    msg.extend_from_slice(recovery_pub);
    msg.extend_from_slice(nonce);
    msg
}

#[must_use]
pub fn recover_device_message(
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

/// # Errors
///
/// Returns [`ClientError::Challenge`] when the relay nonce is not 32 bytes.
pub fn require_nonce32(nonce: &[u8]) -> Result<(), ClientError> {
    if nonce.len() == 32 {
        Ok(())
    } else {
        Err(ClientError::Challenge)
    }
}

/// True when `qr_host` names the same relay as `configured`, and `http://` is loopback-only.
#[must_use]
pub fn qr_host_allowed(qr_host: &str, configured: &str) -> bool {
    let Some(qr) = canonical_relay_endpoint(qr_host) else {
        return false;
    };
    let Some(want) = canonical_relay_endpoint(configured) else {
        return false;
    };
    if qr != want {
        return false;
    }
    if qr.0 == "https" {
        return true;
    }
    qr.0 == "http" && matches!(qr.1.as_str(), "localhost" | "127.0.0.1" | "::1")
}

fn canonical_relay_endpoint(raw: &str) -> Option<(String, String, u16)> {
    let normalized = crate::store::normalize_relay_url(raw);
    let trimmed = normalized.trim();
    let (scheme, rest, default_port) = if let Some(r) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
    {
        ("https", r, 443u16)
    } else if let Some(r) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("HTTP://"))
    {
        ("http", r, 80u16)
    } else {
        let lower = trimmed.to_ascii_lowercase();
        if let Some(r) = lower.strip_prefix("https://") {
            let hostport = r.split('/').next().unwrap_or("");
            let (host, port) = split_host_port(hostport, 443)?;
            return Some(("https".to_owned(), host, port));
        }
        if let Some(r) = lower.strip_prefix("http://") {
            let hostport = r.split('/').next().unwrap_or("");
            let (host, port) = split_host_port(hostport, 80)?;
            return Some(("http".to_owned(), host, port));
        }
        return None;
    };
    let hostport = rest.split('/').next().unwrap_or("");
    let (host, port) = split_host_port(hostport, default_port)?;
    Some((scheme.to_owned(), host, port))
}

fn split_host_port(raw: &str, default_port: u16) -> Option<(String, u16)> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if let Some(rest) = lower.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        let port = if tail.is_empty() {
            default_port
        } else {
            tail.strip_prefix(':')?.parse::<u16>().ok()?
        };
        return Some((host.to_owned(), port));
    }
    if let Some((host, port_str)) = lower.rsplit_once(':')
        && !host.is_empty()
        && !host.contains(':')
        && port_str.chars().all(|ch| ch.is_ascii_digit())
    {
        let port = port_str.parse::<u16>().ok()?;
        return Some((host.to_owned(), port));
    }
    Some((lower, default_port))
}

#[cfg(test)]
mod tests {
    use super::{qr_host_allowed, require_nonce32};

    #[test]
    fn qr_host_must_match_the_configured_relay() {
        assert!(qr_host_allowed(
            "https://lockin.poplabs.dev",
            "https://lockin.poplabs.dev"
        ));
        assert!(qr_host_allowed("http://127.0.0.1:8790", "127.0.0.1:8790"));
        assert!(!qr_host_allowed(
            "https://evil.example",
            "https://lockin.poplabs.dev"
        ));
        assert!(!qr_host_allowed(
            "http://evil.example",
            "http://evil.example"
        ));
        assert!(require_nonce32(&[0u8; 32]).is_ok());
        assert!(require_nonce32(&[0u8; 16]).is_err());
    }
}
