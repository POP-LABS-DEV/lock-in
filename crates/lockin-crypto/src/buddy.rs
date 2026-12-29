use crate::error::BuddyError;
use crate::identity::verify;

pub struct DecisionCheck<'a> {
    pub partner: &'a [u8; 32],
    pub message: &'a [u8],
    pub signature: &'a [u8],
    pub approved_minutes: i32,
    pub approved: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GrantMint {
    pub minutes: i32,
    pub approvers: Vec<[u8; 32]>,
}

/// Count distinct linked partners. A grant minted here is not a device unlock.
///
/// # Errors
///
/// Returns [`BuddyError::Signature`], [`BuddyError::Unlinked`], [`BuddyError::Minutes`],
/// [`BuddyError::Quorum`], or [`BuddyError::Empty`].
pub fn mint_grant(
    allowed: &[[u8; 32]],
    decisions: &[DecisionCheck<'_>],
    asked_minutes: i32,
    min_approvals: usize,
    cap: i32,
) -> Result<GrantMint, BuddyError> {
    if min_approvals == 0 || decisions.is_empty() {
        return Err(BuddyError::Empty);
    }
    if asked_minutes <= 0 || cap <= 0 || asked_minutes > cap {
        return Err(BuddyError::Minutes);
    }
    let mut approvers = Vec::new();
    let mut minutes = asked_minutes;
    for decision in decisions {
        if !decision.approved {
            continue;
        }
        if !allowed.iter().any(|partner| partner == decision.partner) {
            return Err(BuddyError::Unlinked);
        }
        verify(decision.partner, decision.message, decision.signature)
            .map_err(|_| BuddyError::Signature)?;
        if !decision_commits(decision.message, decision.approved_minutes) {
            return Err(BuddyError::Signature);
        }
        if decision.approved_minutes <= 0 || decision.approved_minutes > asked_minutes {
            return Err(BuddyError::Minutes);
        }
        if approvers.iter().any(|partner| partner == decision.partner) {
            continue;
        }
        approvers.push(*decision.partner);
        if decision.approved_minutes < minutes {
            minutes = decision.approved_minutes;
        }
    }
    if approvers.len() < min_approvals {
        return Err(BuddyError::Quorum);
    }
    Ok(GrantMint { minutes, approvers })
}

/// True when `message` binds a non-empty request id, `approved == true`, and `approved_minutes`.
fn decision_commits(message: &[u8], approved_minutes: i32) -> bool {
    if let Some((request_id, minutes, approved)) = parse_grant_decision(message) {
        return approved && !request_id.is_empty() && minutes == approved_minutes;
    }
    if message.iter().any(|&b| !(0x20..=0x7e).contains(&b)) {
        return false;
    }
    let Ok(text) = std::str::from_utf8(message) else {
        return false;
    };
    let mut parts = text.split('|');
    let Some(request_id) = parts.next() else {
        return false;
    };
    let Some(minutes) = parts.next().and_then(|part| part.parse::<i32>().ok()) else {
        return false;
    };
    if request_id.is_empty() || minutes != approved_minutes {
        return false;
    }
    matches!(parts.next(), Some("approved" | "true" | "1")) && parts.next().is_none()
}

fn parse_grant_decision(bytes: &[u8]) -> Option<(String, i32, bool)> {
    let mut index = 0;
    let mut request_id = None;
    let mut status = 0i32;
    let mut minutes = 0i32;
    while index < bytes.len() {
        let key = read_varint(bytes, &mut index)?;
        let field = key >> 3;
        let wire = key & 7;
        match (field, wire) {
            (1, 2) => {
                let raw = read_len(bytes, &mut index)?;
                request_id = Some(std::str::from_utf8(raw).ok()?.to_owned());
            }
            (2, 0) => status = i32::try_from(read_varint(bytes, &mut index)?).ok()?,
            (4, 0) => minutes = decode_int32(read_varint(bytes, &mut index)?),
            (_, 0) => {
                let _ = read_varint(bytes, &mut index)?;
            }
            (_, 1) => {
                index = index.checked_add(8)?;
                if index > bytes.len() {
                    return None;
                }
            }
            (_, 2) => {
                let _ = read_len(bytes, &mut index)?;
            }
            (_, 5) => {
                index = index.checked_add(4)?;
                if index > bytes.len() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some((request_id?, minutes, status == 2))
}

fn decode_int32(value: u64) -> i32 {
    let bytes = value.to_le_bytes();
    i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_varint(bytes: &[u8], index: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in 0..10 {
        let byte = *bytes.get(*index)?;
        *index += 1;
        value |= u64::from(byte & 0x7f) << (shift * 7);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn read_len<'a>(bytes: &'a [u8], index: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(read_varint(bytes, index)?).ok()?;
    let end = index.checked_add(len)?;
    let slice = bytes.get(*index..end)?;
    *index = end;
    Some(slice)
}

#[cfg(test)]
mod tests {
    use super::{DecisionCheck, mint_grant};
    use crate::error::BuddyError;
    use crate::identity::RelayKey;

    #[test]
    #[allow(clippy::too_many_lines)]
    fn two_partners_mint_a_grant_and_the_bad_cases_fail() {
        let first = RelayKey::generate();
        let second = RelayKey::generate();
        let outsider = RelayKey::generate();
        let first_public = first.public_key();
        let second_public = second.public_key();
        let outsider_public = outsider.public_key();
        let message = b"req-1|30|approved";
        let second_message = b"req-1|20|approved";
        let first_sig = first.sign(message);
        let second_sig = second.sign(second_message);
        let outsider_sig = outsider.sign(message);
        let allowed = [first_public, second_public];
        let ok = mint_grant(
            &allowed,
            &[
                DecisionCheck {
                    partner: &first_public,
                    message,
                    signature: &first_sig,
                    approved_minutes: 30,
                    approved: true,
                },
                DecisionCheck {
                    partner: &second_public,
                    message: second_message,
                    signature: &second_sig,
                    approved_minutes: 20,
                    approved: true,
                },
            ],
            30,
            2,
            30,
        )
        .expect("mint");
        assert_eq!(ok.minutes, 20);
        assert_eq!(ok.approvers.len(), 2);

        let forged = [0u8; 64];
        let err = mint_grant(
            &allowed,
            &[DecisionCheck {
                partner: &first_public,
                message,
                signature: &forged,
                approved_minutes: 30,
                approved: true,
            }],
            30,
            1,
            30,
        );
        assert_eq!(err, Err(BuddyError::Signature));

        let err = mint_grant(
            &allowed,
            &[DecisionCheck {
                partner: &outsider_public,
                message,
                signature: &outsider_sig,
                approved_minutes: 30,
                approved: true,
            }],
            30,
            1,
            30,
        );
        assert_eq!(err, Err(BuddyError::Unlinked));

        let err = mint_grant(
            &allowed,
            &[DecisionCheck {
                partner: &first_public,
                message,
                signature: &first_sig,
                approved_minutes: 40,
                approved: true,
            }],
            30,
            1,
            30,
        );
        assert_eq!(err, Err(BuddyError::Signature));

        let long_message = b"req-1|40|approved";
        let long_sig = first.sign(long_message);
        let err = mint_grant(
            &allowed,
            &[DecisionCheck {
                partner: &first_public,
                message: long_message,
                signature: &long_sig,
                approved_minutes: 40,
                approved: true,
            }],
            30,
            1,
            30,
        );
        assert_eq!(err, Err(BuddyError::Minutes));

        let err = mint_grant(
            &allowed,
            &[
                DecisionCheck {
                    partner: &first_public,
                    message,
                    signature: &first_sig,
                    approved_minutes: 30,
                    approved: true,
                },
                DecisionCheck {
                    partner: &first_public,
                    message,
                    signature: &first_sig,
                    approved_minutes: 30,
                    approved: true,
                },
            ],
            30,
            2,
            30,
        );
        assert_eq!(err, Err(BuddyError::Quorum));
    }

    #[test]
    fn mint_rejects_a_message_that_does_not_commit_to_the_decision() {
        let key = RelayKey::generate();
        let public = key.public_key();
        let message = b"unrelated-bytes";
        let signature = key.sign(message);
        let err = mint_grant(
            &[public],
            &[DecisionCheck {
                partner: &public,
                message,
                signature: &signature,
                approved_minutes: 15,
                approved: true,
            }],
            15,
            1,
            30,
        );
        assert_eq!(err, Err(BuddyError::Signature));
    }
}
