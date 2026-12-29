use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::CryptoError;
use crate::kdf::hkdf32;

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const MAX_SKIP: u64 = 1000;

#[derive(ZeroizeOnDrop)]
pub struct Ratchet {
    chain: [u8; 32],
    index: u64,
    skipped: Vec<(u64, [u8; 32])>,
}

impl Ratchet {
    /// # Errors
    ///
    /// Returns [`CryptoError::Key`] when the root cannot be expanded.
    pub fn from_root(root: &[u8; 32], direction: &str) -> Result<Self, CryptoError> {
        let chain = hkdf32(root, b"lockin-ratchet-v1", direction.as_bytes())?;
        Ok(Self {
            chain,
            index: 0,
            skipped: Vec::new(),
        })
    }

    /// # Errors
    ///
    /// Returns [`CryptoError::RatchetGap`] when the index jumps by more than 1000,
    /// and [`CryptoError::RatchetReplay`] when that index was already consumed.
    pub fn key_at(&mut self, want: u64) -> Result<[u8; 32], CryptoError> {
        if let Some(position) = self.skipped.iter().position(|(index, _)| *index == want) {
            let mut taken = self.skipped.swap_remove(position).1;
            let key = taken;
            taken.zeroize();
            return Ok(key);
        }
        if want < self.index {
            return Err(CryptoError::RatchetReplay);
        }
        if want - self.index > MAX_SKIP {
            return Err(CryptoError::RatchetGap);
        }
        while self.index < want {
            let skipped = self.advance()?;
            let index = self.index - 1;
            self.skipped.push((index, skipped));
        }
        let Ok(max_skip) = usize::try_from(MAX_SKIP) else {
            return Err(CryptoError::RatchetGap);
        };
        if self.skipped.len() > max_skip {
            let extra = self.skipped.len() - max_skip;
            for (_, mut key) in self.skipped.drain(0..extra) {
                key.zeroize();
            }
        }
        self.advance()
    }

    fn advance(&mut self) -> Result<[u8; 32], CryptoError> {
        let key = hkdf32(&self.chain, b"", b"msg")?;
        let next = hkdf32(&self.chain, b"", b"chain")?;
        self.chain.zeroize();
        self.chain = next;
        self.index += 1;
        Ok(key)
    }
}

#[must_use]
pub fn epoch_due(last_unix_ms: i64, now_unix_ms: i64, device_rotated: bool) -> bool {
    device_rotated || now_unix_ms.saturating_sub(last_unix_ms) >= WEEK_MS
}

#[cfg(test)]
mod tests {
    use super::{Ratchet, epoch_due};

    #[test]
    fn both_directions_agree_across_a_skip_and_a_replay() {
        let root = [8u8; 32];
        let mut send = Ratchet::from_root(&root, "a-to-b").unwrap();
        let mut recv = Ratchet::from_root(&root, "a-to-b").unwrap();
        let first = send.key_at(0).unwrap();
        let _second = send.key_at(1).unwrap();
        let third = send.key_at(2).unwrap();
        assert_eq!(recv.key_at(2).unwrap(), third);
        assert_eq!(recv.key_at(0).unwrap(), first);
        assert!(recv.key_at(0).is_err());
        assert!(recv.key_at(2000).is_err());
        assert!(epoch_due(0, 8 * 24 * 60 * 60 * 1000, false));
        assert!(epoch_due(0, 1, true));
        assert!(!epoch_due(0, 1, false));
    }
}
