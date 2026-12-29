use sha2::{Digest, Sha256};

/// 60 bits of `SHA-256` over the two keys in sorted order, shown as five groups of four digits.
#[must_use]
pub fn safety_number(left: &[u8; 32], right: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"lockin-safety-v1");
    if left <= right {
        hasher.update(left);
        hasher.update(right);
    } else {
        hasher.update(right);
        hasher.update(left);
    }
    digits_from_hash(&hasher.finalize())
}

/// Both devices can compute this from the two identity keys and the ephemeral public key in the transfer.
#[must_use]
pub fn transfer_sas(sender_x: &[u8; 32], recipient_x: &[u8; 32], ephemeral: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"lockin-sas-v1");
    if sender_x <= recipient_x {
        hasher.update(sender_x);
        hasher.update(recipient_x);
    } else {
        hasher.update(recipient_x);
        hasher.update(sender_x);
    }
    hasher.update(ephemeral);
    digits_from_hash(&hasher.finalize())
}

fn digits_from_hash(digest: &[u8]) -> String {
    let mut wide = [0u8; 8];
    wide.copy_from_slice(&digest[..8]);
    wide[7] &= 0xf0;
    // 60 bits fit in at most 19 decimal digits (`2^60 - 1` is 19 digits).
    // Width 20 keeps five groups of four after space insertion, matching
    // existing safety-number and SAS test vectors.
    let value = u64::from_be_bytes(wide) >> 4;
    let raw = format!("{value:020}");
    let mut grouped = String::with_capacity(24);
    for (index, ch) in raw.chars().enumerate() {
        if index > 0 && index.is_multiple_of(4) {
            grouped.push(' ');
        }
        grouped.push(ch);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::safety_number;

    #[test]
    fn order_does_not_change_the_number() {
        let left = [1u8; 32];
        let right = [2u8; 32];
        let number = safety_number(&left, &right);
        assert_eq!(number, safety_number(&right, &left));
        assert_ne!(number, safety_number(&left, &left));
        assert_eq!(number.chars().filter(|ch| *ch == ' ').count(), 4);
    }
}
