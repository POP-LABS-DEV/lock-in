use crate::error::CryptoError;
use crate::identity::{RelayKey, verify};

const TICKET: &[u8] = b"lockin-author-ticket-v1";
const EMERGENCY: &[u8] = b"lockin-emergency-v1\n";

#[derive(Debug, PartialEq, Eq)]
pub struct AuthorTicket {
    pub device_id: String,
    pub expires_at_unix_ms: i64,
    pub daily_quota: u32,
}

/// # Errors
///
/// Returns [`CryptoError::Ticket`] when the device id is empty or longer than 64 bytes.
pub fn sign_ticket(key: &RelayKey, ticket: &AuthorTicket) -> Result<Vec<u8>, CryptoError> {
    let body = ticket_body(ticket)?;
    let signature = key.sign(&body);
    let mut out = body;
    out.extend_from_slice(&signature);
    Ok(out)
}

/// # Errors
///
/// Returns [`CryptoError::Ticket`] when the signature is wrong or the ticket has expired.
pub fn open_ticket(
    public: &[u8; 32],
    bytes: &[u8],
    now_unix_ms: i64,
) -> Result<AuthorTicket, CryptoError> {
    if bytes.len() < 64 {
        return Err(CryptoError::Ticket);
    }
    let (body, signature) = bytes.split_at(bytes.len() - 64);
    verify(public, body, signature)?;
    let ticket = parse_ticket(body)?;
    if ticket.expires_at_unix_ms <= now_unix_ms {
        return Err(CryptoError::Ticket);
    }
    Ok(ticket)
}

#[derive(Debug, PartialEq, Eq)]
pub struct EmergencyClaim {
    pub generation: i64,
    pub request_code: String,
    pub issued_at_unix_ms: i64,
}

#[must_use]
pub fn emergency_message(generation: i64, request_code: &str, issued_at_unix_ms: i64) -> Vec<u8> {
    let mut message = EMERGENCY.to_vec();
    message.extend_from_slice(generation.to_string().as_bytes());
    message.push(b'\n');
    message.extend_from_slice(request_code.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(issued_at_unix_ms.to_string().as_bytes());
    message
}

/// # Errors
///
/// Returns [`CryptoError::Signature`] when the admin signature does not match, or the body is not a claim.
pub fn open_emergency(
    public: &[u8; 32],
    message: &[u8],
    signature: &[u8],
) -> Result<EmergencyClaim, CryptoError> {
    verify(public, message, signature)?;
    parse_emergency(message)
}

fn ticket_body(ticket: &AuthorTicket) -> Result<Vec<u8>, CryptoError> {
    let id = ticket.device_id.as_bytes();
    if id.is_empty() || id.len() > 64 {
        return Err(CryptoError::Ticket);
    }
    let mut body = Vec::with_capacity(TICKET.len() + 1 + id.len() + 12);
    body.extend_from_slice(TICKET);
    body.push(u8::try_from(id.len()).map_err(|_| CryptoError::Ticket)?);
    body.extend_from_slice(id);
    body.extend_from_slice(&ticket.expires_at_unix_ms.to_be_bytes());
    body.extend_from_slice(&ticket.daily_quota.to_be_bytes());
    Ok(body)
}

fn parse_ticket(body: &[u8]) -> Result<AuthorTicket, CryptoError> {
    if body.len() < TICKET.len() + 1 + 12 || !body.starts_with(TICKET) {
        return Err(CryptoError::Ticket);
    }
    let rest = &body[TICKET.len()..];
    let len = rest[0] as usize;
    if rest.len() != 1 + len + 12 {
        return Err(CryptoError::Ticket);
    }
    #[allow(clippy::range_plus_one)]
    let id = &rest[1..1 + len];
    let device_id = std::str::from_utf8(id)
        .map_err(|_| CryptoError::Ticket)?
        .to_owned();
    let exp_bytes: [u8; 8] = rest[1 + len..1 + len + 8]
        .try_into()
        .map_err(|_| CryptoError::Ticket)?;
    let quota_bytes: [u8; 4] = rest[1 + len + 8..]
        .try_into()
        .map_err(|_| CryptoError::Ticket)?;
    Ok(AuthorTicket {
        device_id,
        expires_at_unix_ms: i64::from_be_bytes(exp_bytes),
        daily_quota: u32::from_be_bytes(quota_bytes),
    })
}

fn parse_emergency(message: &[u8]) -> Result<EmergencyClaim, CryptoError> {
    let text = std::str::from_utf8(message).map_err(|_| CryptoError::Envelope)?;
    let rest = text
        .strip_prefix("lockin-emergency-v1\n")
        .ok_or(CryptoError::Envelope)?;
    let mut lines = rest.split('\n');
    let generation = lines
        .next()
        .ok_or(CryptoError::Envelope)?
        .parse::<i64>()
        .map_err(|_| CryptoError::Envelope)?;
    let request_code = lines.next().ok_or(CryptoError::Envelope)?.to_owned();
    let issued_at_unix_ms = lines
        .next()
        .ok_or(CryptoError::Envelope)?
        .parse::<i64>()
        .map_err(|_| CryptoError::Envelope)?;
    if lines.next().is_some() || request_code.is_empty() {
        return Err(CryptoError::Envelope);
    }
    Ok(EmergencyClaim {
        generation,
        request_code,
        issued_at_unix_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::{AuthorTicket, emergency_message, open_emergency, open_ticket, sign_ticket};
    use crate::error::CryptoError;
    use crate::identity::RelayKey;

    #[test]
    fn a_ticket_expires() {
        let key = RelayKey::generate();
        let ticket = AuthorTicket {
            device_id: "phone".to_owned(),
            expires_at_unix_ms: 1_000,
            daily_quota: 50,
        };
        let bytes = sign_ticket(&key, &ticket).unwrap();
        let opened = open_ticket(&key.public_key(), &bytes, 500).unwrap();
        assert_eq!(opened.device_id, "phone");
        assert_eq!(opened.daily_quota, 50);
        assert!(open_ticket(&key.public_key(), &bytes, 1_000).is_err());
    }

    #[test]
    fn ticket_expiry_boundary_and_wrong_key_invariants() {
        let legitimate_key = RelayKey::generate();
        let rogue_key = RelayKey::generate();
        let ticket = AuthorTicket {
            device_id: "audit-device-01".to_owned(),
            expires_at_unix_ms: 1_700_000_000_000,
            daily_quota: 25,
        };
        let bytes = sign_ticket(&legitimate_key, &ticket).expect("sign ticket");

        // 1. One millisecond before expiry opens cleanly
        let opened = open_ticket(
            &legitimate_key.public_key(),
            &bytes,
            ticket.expires_at_unix_ms - 1,
        )
        .expect("valid ticket before deadline");
        assert_eq!(opened.device_id, "audit-device-01");
        assert_eq!(opened.daily_quota, 25);

        // 2. Exact deadline millisecond fails closed
        assert_eq!(
            open_ticket(
                &legitimate_key.public_key(),
                &bytes,
                ticket.expires_at_unix_ms
            )
            .unwrap_err(),
            CryptoError::Ticket
        );

        // 3. Past deadline fails closed
        assert_eq!(
            open_ticket(
                &legitimate_key.public_key(),
                &bytes,
                ticket.expires_at_unix_ms + 1_000
            )
            .unwrap_err(),
            CryptoError::Ticket
        );

        // 4. Ticket opened with wrong/rogue key fails closed
        assert_eq!(
            open_ticket(&rogue_key.public_key(), &bytes, 1_000_000).unwrap_err(),
            CryptoError::Signature
        );

        // 5. Tampered ticket payload fails signature check
        let mut tampered = bytes.clone();
        tampered[10] ^= 0x01;
        assert_eq!(
            open_ticket(&legitimate_key.public_key(), &tampered, 1_000_000).unwrap_err(),
            CryptoError::Signature
        );

        // 6. Truncated ticket (< 64 bytes) rejected
        assert_eq!(
            open_ticket(&legitimate_key.public_key(), &[0u8; 32], 1_000_000).unwrap_err(),
            CryptoError::Ticket
        );
    }

    #[test]
    fn an_emergency_claim_round_trips() {
        let key = RelayKey::generate();
        let message = emergency_message(3, "AB12CD", 50);
        let signature = key.sign(&message);
        let claim = open_emergency(&key.public_key(), &message, &signature).unwrap();
        assert_eq!(claim.generation, 3);
        assert_eq!(claim.request_code, "AB12CD");
        assert!(open_emergency(&key.public_key(), &message, &[0u8; 64]).is_err());
    }

    #[test]
    fn emergency_claim_wrong_key_and_tamper_fails_closed() {
        let admin_key = RelayKey::generate();
        let rogue_key = RelayKey::generate();
        let message = emergency_message(7, "EMERG-999", 1_700_000_000_000);
        let sig = admin_key.sign(&message);

        // Valid claim
        let claim = open_emergency(&admin_key.public_key(), &message, &sig).expect("valid claim");
        assert_eq!(claim.generation, 7);
        assert_eq!(claim.request_code, "EMERG-999");
        assert_eq!(claim.issued_at_unix_ms, 1_700_000_000_000);

        // 1. Claim from wrong key fails signature check
        assert_eq!(
            open_emergency(&rogue_key.public_key(), &message, &sig).unwrap_err(),
            CryptoError::Signature
        );

        // 2. Tampered message fails signature check
        let mut tampered_msg = message.clone();
        let last = tampered_msg.len() - 1;
        tampered_msg[last] ^= 0x01;
        assert_eq!(
            open_emergency(&admin_key.public_key(), &tampered_msg, &sig).unwrap_err(),
            CryptoError::Signature
        );

        // 3. Corrupted signature fails signature check
        let mut tampered_sig = sig;
        tampered_sig[0] ^= 0x01;
        assert_eq!(
            open_emergency(&admin_key.public_key(), &message, &tampered_sig).unwrap_err(),
            CryptoError::Signature
        );

        // 4. Rogue claim with empty request code or malformed body
        let bad_msg = b"lockin-emergency-v1\n1\n\n100\n";
        let bad_sig = admin_key.sign(bad_msg);
        assert_eq!(
            open_emergency(&admin_key.public_key(), bad_msg, &bad_sig).unwrap_err(),
            CryptoError::Envelope
        );
    }
}
