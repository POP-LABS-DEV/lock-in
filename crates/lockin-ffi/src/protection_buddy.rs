//! Signed buddy proof for the primary protection stack.
//!
//! A grant that lives only in the phone ledger does not pass. A night-pass
//! request does not pass. Signatures are checked with [`mint_grant`]. This
//! module does not read the offline stack.
//!
//! `LBP1` is version 1 of this proof. Little-endian:
//!
//! ```text
//! magic          4 bytes  b"LBP1". Any other magic is an unknown version.
//! request_len    u32
//! request        GrantRequest bytes
//! allowed_len    u16      at most 8
//! allowed_keys   32 bytes each
//! decision_len   u16      1 to 8
//! decision       signer key (32), message_len u32, message (at most 4096),
//!                signature_len u32, signature (at most 128)
//! ```
//!
//! The allowed keys are layout, not a trust root. A short buffer is truncated.
//! Bytes after the last decision are an unknown field. Both are rejected.
//! Paired signer-to-partnership bindings live in `buddy-signers` (`LBS1`).

use std::path::{Path, PathBuf};

#[cfg(test)]
use lockin_crypto::write_secret;
use lockin_crypto::{DecisionCheck, mint_grant};
use lockin_proto::commitment::v1::{GrantDecision, GrantRequest, GrantRequestStatus, grant_scope};
use prost::Message;

pub(crate) const PROTECTION_GRANT_REASON: &str = "Allow a change to device protection.";

const MAGIC: &[u8; 4] = b"LBP1";
const SIGNERS_MAGIC: &[u8; 4] = b"LBS1";
const SIGNERS_NAME: &str = "buddy-signers";
const MINUTE_MS: i64 = 60_000;
const MAX_SIGNERS: usize = 32;
const MAX_PARTNERSHIP_ID: usize = 256;

pub(crate) struct SignedBuddy {
    pub partnership_id: String,
    pub starts_at_unix_ms: i64,
    pub ends_at_unix_ms: i64,
}

/// One paired buddy. The public key is the partner established at link time.
pub(crate) struct TrustedBuddy {
    pub partnership_id: String,
    pub public_key: [u8; 32],
}

#[cfg(test)]
pub(crate) struct ProofPart<'a> {
    pub partner: &'a [u8; 32],
    pub message: &'a [u8],
    pub signature: &'a [u8],
}

/// Distinct verified approvals. `None` when the bytes are not a protection
/// level-edit, a signature fails, the signer is not a paired buddy for that
/// partnership, or the quorum is short.
///
/// `trusted` is the local pairing, not the allowed list inside the proof.
/// `min_approvals` of 0 still asks [`mint_grant`] for one. Each window is
/// `[decided_at, decided_at + minutes)`.
#[must_use]
pub(crate) fn signed_buddies(
    proof: &[u8],
    min_approvals: i32,
    trusted: &[TrustedBuddy],
) -> Option<Vec<SignedBuddy>> {
    let verified = verified_buddies(proof, min_approvals, trusted, is_protection)?;
    let span = i64::from(verified.minutes).saturating_mul(MINUTE_MS);
    Some(
        verified
            .decisions
            .into_iter()
            .map(|decision| SignedBuddy {
                partnership_id: decision.partnership_id,
                starts_at_unix_ms: decision.decided_at_unix_ms,
                ends_at_unix_ms: decision.decided_at_unix_ms.saturating_add(span),
            })
            .collect(),
    )
}

/// A quorum of signed buddy approvals for one request, and the minutes they mint.
pub(crate) struct VerifiedApprovals {
    pub request: GrantRequest,
    pub decisions: Vec<GrantDecision>,
    pub minutes: i32,
}

/// Verifies a proof for a request that `accept` recognizes. The same signature,
/// pairing, and quorum rules apply to every request kind.
#[must_use]
pub(crate) fn verified_buddies(
    proof: &[u8],
    min_approvals: i32,
    trusted: &[TrustedBuddy],
    accept: fn(&GrantRequest) -> bool,
) -> Option<VerifiedApprovals> {
    let parsed = parse_proof(proof)?;
    if trusted.is_empty() || !accept(&parsed.request) {
        return None;
    }
    let quorum = if min_approvals > 0 {
        usize::try_from(min_approvals).unwrap_or(usize::MAX)
    } else {
        1
    };
    let mut kept = Vec::with_capacity(parsed.parts.len());
    let mut signers = Vec::with_capacity(parsed.parts.len());
    for part in &parsed.parts {
        let decision = GrantDecision::decode(part.message).ok()?;
        if !binds_request(&parsed.request, &decision, accept) {
            return None;
        }
        if !trusted.iter().any(|row| {
            row.public_key == *part.partner && row.partnership_id == decision.partnership_id
        }) {
            return None;
        }
        signers.push(*part.partner);
        kept.push(decision);
    }
    let checks: Vec<DecisionCheck<'_>> = parsed
        .parts
        .iter()
        .zip(kept.iter())
        .map(|(part, decision)| DecisionCheck {
            partner: part.partner,
            message: part.message,
            signature: part.signature,
            approved_minutes: decision.approved_minutes,
            approved: true,
        })
        .collect();
    let asked = parsed.request.custom_minutes;
    let minted = mint_grant(&signers, &checks, asked, quorum, asked).ok()?;
    Some(VerifiedApprovals {
        request: parsed.request,
        decisions: kept,
        minutes: minted.minutes,
    })
}

/// The decision is signed for this request, and `accept` recognizes the request.
fn binds_request(
    request: &GrantRequest,
    decision: &GrantDecision,
    accept: fn(&GrantRequest) -> bool,
) -> bool {
    accept(request)
        && decision.request_id == request.id
        && !decision.request_id.is_empty()
        && !decision.partnership_id.is_empty()
        && decision.signature.is_empty()
        && decision.status == GrantRequestStatus::Approved as i32
}

/// Paired buddies for this files directory. Empty when the file is missing,
/// truncated, or an unknown version.
#[must_use]
pub(crate) fn load_trusted(files_dir: &str) -> Vec<TrustedBuddy> {
    let primary = Path::new(files_dir).join(SIGNERS_NAME);
    if primary.is_file() {
        return read_signers(&primary).unwrap_or_default();
    }
    let Some(buddy) = credential_buddy_dir(files_dir) else {
        return Vec::new();
    };
    read_signers(&buddy.join(SIGNERS_NAME)).unwrap_or_default()
}

/// Writes version 1 of `buddy-signers` next to the commitment files.
#[cfg(test)]
#[must_use]
pub(crate) fn store_trusted(files_dir: &str, trusted: &[TrustedBuddy]) -> bool {
    if trusted.len() > MAX_SIGNERS {
        return false;
    }
    let mut out = Vec::new();
    out.extend_from_slice(SIGNERS_MAGIC);
    let Ok(count) = u16::try_from(trusted.len()) else {
        return false;
    };
    out.extend_from_slice(&count.to_le_bytes());
    for row in trusted {
        let id = row.partnership_id.as_bytes();
        if id.is_empty() || id.len() > MAX_PARTNERSHIP_ID {
            return false;
        }
        let Ok(id_len) = u16::try_from(id.len()) else {
            return false;
        };
        out.extend_from_slice(&row.public_key);
        out.extend_from_slice(&id_len.to_le_bytes());
        out.extend_from_slice(id);
    }
    write_secret(&Path::new(files_dir).join(SIGNERS_NAME), &out).is_ok()
}

/// `LBP1`, then the request, the allowed keys, and each signed decision.
/// Protection tests build these bytes. The library only parses them.
#[cfg(test)]
#[must_use]
pub(crate) fn encode_proof(
    request: &GrantRequest,
    allowed: &[[u8; 32]],
    parts: &[ProofPart<'_>],
) -> Vec<u8> {
    let request_bytes = request.encode_to_vec();
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    push_u32(
        &mut out,
        u32::try_from(request_bytes.len()).unwrap_or(u32::MAX),
    );
    out.extend_from_slice(&request_bytes);
    push_u16(&mut out, u16::try_from(allowed.len()).unwrap_or(u16::MAX));
    for key in allowed {
        out.extend_from_slice(key);
    }
    push_u16(&mut out, u16::try_from(parts.len()).unwrap_or(u16::MAX));
    for part in parts {
        out.extend_from_slice(part.partner);
        push_u32(
            &mut out,
            u32::try_from(part.message.len()).unwrap_or(u32::MAX),
        );
        out.extend_from_slice(part.message);
        push_u32(
            &mut out,
            u32::try_from(part.signature.len()).unwrap_or(u32::MAX),
        );
        out.extend_from_slice(part.signature);
    }
    out
}

fn is_protection(request: &GrantRequest) -> bool {
    let Some(scope) = request.scope.as_ref() else {
        return false;
    };
    matches!(scope.kind, Some(grant_scope::Kind::LevelEdit(_)))
        && request.reason == PROTECTION_GRANT_REASON
}

struct Parsed<'a> {
    request: GrantRequest,
    parts: Vec<Part<'a>>,
}

struct Part<'a> {
    partner: &'a [u8; 32],
    message: &'a [u8],
    signature: &'a [u8],
}

fn parse_proof(proof: &[u8]) -> Option<Parsed<'_>> {
    let mut rest = proof;
    if read_exact(&mut rest, 4)? != MAGIC {
        return None;
    }
    let request_len = usize::try_from(read_u32(&mut rest)?).ok()?;
    let request = GrantRequest::decode(read_exact(&mut rest, request_len)?).ok()?;
    let allowed_count = usize::from(read_u16(&mut rest)?);
    if allowed_count > 8 {
        return None;
    }
    for _ in 0..allowed_count {
        read_exact(&mut rest, 32)?;
    }
    let decision_count = usize::from(read_u16(&mut rest)?);
    if decision_count == 0 || decision_count > 8 {
        return None;
    }
    let mut parts = Vec::with_capacity(decision_count);
    for _ in 0..decision_count {
        let partner_bytes = read_exact(&mut rest, 32)?;
        let partner: &[u8; 32] = partner_bytes.try_into().ok()?;
        let message_len = usize::try_from(read_u32(&mut rest)?).ok()?;
        if message_len > 4096 {
            return None;
        }
        let message = read_exact(&mut rest, message_len)?;
        let signature_len = usize::try_from(read_u32(&mut rest)?).ok()?;
        if signature_len > 128 {
            return None;
        }
        let signature = read_exact(&mut rest, signature_len)?;
        parts.push(Part {
            partner,
            message,
            signature,
        });
    }
    rest.is_empty().then_some(Parsed { request, parts })
}

fn read_signers(path: &Path) -> Option<Vec<TrustedBuddy>> {
    let bytes = std::fs::read(path).ok()?;
    let mut rest = bytes.as_slice();
    if read_exact(&mut rest, 4)? != SIGNERS_MAGIC {
        return None;
    }
    let count = usize::from(read_u16(&mut rest)?);
    if count > MAX_SIGNERS {
        return None;
    }
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let key = read_exact(&mut rest, 32)?;
        let public_key = key.try_into().ok()?;
        let id_len = usize::from(read_u16(&mut rest)?);
        if id_len == 0 || id_len > MAX_PARTNERSHIP_ID {
            return None;
        }
        let id = read_exact(&mut rest, id_len)?;
        let partnership_id = std::str::from_utf8(id).ok()?.to_owned();
        rows.push(TrustedBuddy {
            partnership_id,
            public_key,
        });
    }
    rest.is_empty().then_some(rows)
}

/// Device-protected files live under `user_de`. The session writes the same
/// record under `user/<id>/<pkg>/files/buddy`.
fn credential_buddy_dir(files_dir: &str) -> Option<PathBuf> {
    let translated = files_dir.replace("/user_de/", "/user/");
    if translated == files_dir {
        return None;
    }
    Some(Path::new(&translated).join("buddy"))
}

fn read_exact<'a>(input: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    if input.len() < len {
        return None;
    }
    let (head, tail) = input.split_at(len);
    *input = tail;
    Some(head)
}

fn read_u16(input: &mut &[u8]) -> Option<u16> {
    let bytes = read_exact(input, 2)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn read_u32(input: &mut &[u8]) -> Option<u32> {
    let bytes = read_exact(input, 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

#[cfg(test)]
fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use lockin_crypto::RelayKey;
    use lockin_proto::commitment::v1::{
        GrantDecision, GrantRequest, GrantRequestStatus, GrantScope, LevelEditGrant,
        NightPassGrant, grant_scope,
    };
    use prost::Message;

    use super::{PROTECTION_GRANT_REASON, ProofPart, TrustedBuddy, encode_proof, signed_buddies};

    const NOW: i64 = 1_700_000_000_000;

    fn bound(partnership_id: &str, public_key: [u8; 32]) -> TrustedBuddy {
        TrustedBuddy {
            partnership_id: partnership_id.to_owned(),
            public_key,
        }
    }

    fn signed_approval(
        key: &RelayKey,
        partnership_id: &str,
        night: bool,
        signature_ok: bool,
    ) -> Vec<u8> {
        let public = key.public_key();
        let decision = GrantDecision {
            request_id: "req-1".to_owned(),
            status: GrantRequestStatus::Approved as i32,
            approved_minutes: 30,
            decided_at_unix_ms: NOW,
            partnership_id: partnership_id.to_owned(),
            ..GrantDecision::default()
        };
        let message = decision.encode_to_vec();
        let mut signature = key.sign(&message);
        if !signature_ok {
            signature[0] ^= 0xff;
        }
        let request = GrantRequest {
            id: "req-1".to_owned(),
            reason: if night {
                "Open one app.".to_owned()
            } else {
                PROTECTION_GRANT_REASON.to_owned()
            },
            custom_minutes: 30,
            scope: Some(GrantScope {
                kind: Some(if night {
                    grant_scope::Kind::NightPass(NightPassGrant {
                        night_plan_id: "night".to_owned(),
                    })
                } else {
                    grant_scope::Kind::LevelEdit(LevelEditGrant::default())
                }),
            }),
            ..GrantRequest::default()
        };
        encode_proof(
            &request,
            &[public],
            &[ProofPart {
                partner: &public,
                message: &message,
                signature: &signature,
            }],
        )
    }

    #[test]
    fn a_signed_protection_approval_covers_thirty_minutes() {
        let key = RelayKey::generate();
        let proof = signed_approval(&key, "pair-1", false, true);
        let signed =
            signed_buddies(&proof, 0, &[bound("pair-1", key.public_key())]).expect("proof");
        assert_eq!(signed.len(), 1);
        assert_eq!(signed[0].partnership_id, "pair-1");
        assert_eq!(signed[0].starts_at_unix_ms, NOW);
        assert_eq!(signed[0].ends_at_unix_ms, NOW + 30 * 60_000);
    }

    #[test]
    fn a_grant_a_bad_signature_and_a_night_pass_do_not_verify() {
        let key = RelayKey::generate();
        let trusted = [bound("pair-1", key.public_key())];
        assert!(signed_buddies(b"not a proof", 1, &trusted).is_none());
        let bad = signed_approval(&key, "pair-1", false, false);
        let night = signed_approval(&key, "pair-1", true, true);
        assert!(signed_buddies(&bad, 1, &trusted).is_none());
        assert!(signed_buddies(&night, 1, &trusted).is_none());
    }

    #[test]
    fn a_fresh_key_naming_the_partnership_is_rejected() {
        let configured = RelayKey::generate();
        let attacker = RelayKey::generate();
        let proof = signed_approval(&attacker, "real-pair", false, true);
        assert!(
            signed_buddies(&proof, 1, &[bound("real-pair", configured.public_key())]).is_none()
        );
        assert!(signed_buddies(&proof, 1, &[bound("real-pair", attacker.public_key())]).is_some());
    }

    #[test]
    fn a_truncated_proof_or_an_unknown_field_is_rejected() {
        let key = RelayKey::generate();
        let proof = signed_approval(&key, "pair-1", false, true);
        let trusted = [bound("pair-1", key.public_key())];
        assert!(signed_buddies(&proof, 1, &trusted).is_some());
        assert!(signed_buddies(&proof[..proof.len() - 1], 1, &trusted).is_none());
        let mut unknown_field = proof.clone();
        unknown_field.push(0xff);
        assert!(signed_buddies(&unknown_field, 1, &trusted).is_none());
        let mut unknown_version = proof.clone();
        unknown_version[3] = b'2';
        assert!(signed_buddies(&unknown_version, 1, &trusted).is_none());
    }
}
