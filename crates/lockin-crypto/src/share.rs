//! Unbiased Shamir's Secret Sharing over GF(2^8) (AES irreducible polynomial x^8 + x^4 + x^3 + x + 1).
//!
//! Replaces `sharks` (RUSTSEC-2024-0398) by sampling random polynomial coefficients uniformly over
//! `[0, 255]` from `rand::thread_rng()` and using constant-time bitwise GF(256) arithmetic.

use rand::RngCore;
use zeroize::Zeroizing;

use crate::error::CryptoError;

/// Constant-time multiplication in GF(2^8) modulo `0x11b` (`x^8 + x^4 + x^3 + x + 1`).
#[inline]
const fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0u8;
    let mut i = 0;
    while i < 8 {
        let mask = 0u8.wrapping_sub(b & 1);
        out ^= a & mask;
        let hi = a & 0x80;
        a <<= 1;
        let red = 0u8.wrapping_sub(hi >> 7) & 0x1b;
        a ^= red;
        b >>= 1;
        i += 1;
    }
    out
}

/// Constant-time multiplicative inverse in GF(2^8): `a^254` for `a != 0`, `0` for `a == 0`.
#[inline]
const fn gf_inv(a: u8) -> u8 {
    let a2 = gf_mul(a, a);
    let a4 = gf_mul(a2, a2);
    let a8 = gf_mul(a4, a4);
    let a16 = gf_mul(a8, a8);
    let a32 = gf_mul(a16, a16);
    let a64 = gf_mul(a32, a32);
    let a128 = gf_mul(a64, a64);
    let mut res = gf_mul(a2, a4);
    res = gf_mul(res, a8);
    res = gf_mul(res, a16);
    res = gf_mul(res, a32);
    res = gf_mul(res, a64);
    gf_mul(res, a128)
}

/// Splits `secret` into `count` shares where any `threshold` shares reconstruct `secret`.
///
/// Each share is encoded as `[x, y_0, y_1, ...]` with distinct `x in 1..=count`.
///
/// # Errors
///
/// Returns [`CryptoError::Share`] when `threshold < 2`, `count < threshold`, or `secret` is empty.
pub fn split_secret(secret: &[u8], threshold: u8, count: u8) -> Result<Vec<Vec<u8>>, CryptoError> {
    if threshold < 2 || count < threshold || secret.is_empty() {
        return Err(CryptoError::Share);
    }
    let degree = usize::from(threshold) - 1;
    let mut rng = rand::thread_rng();
    let mut shares: Vec<Vec<u8>> = (1..=count)
        .map(|x| {
            let mut v = Vec::with_capacity(1 + secret.len());
            v.push(x);
            v
        })
        .collect();
    let mut coeffs = Zeroizing::new(vec![0u8; degree]);
    for &byte in secret {
        // Uniformly sample all higher-degree coefficients over [0, 255] (no zero-avoidance bias).
        rng.fill_bytes(&mut coeffs);
        for share in &mut shares {
            let x = share[0];
            // Horner evaluation: c_{t-1}*x^{t-1} + ... + c_1*x + byte
            let mut acc = 0u8;
            for &c in coeffs.iter().rev() {
                acc = gf_mul(acc, x) ^ c;
            }
            acc = gf_mul(acc, x) ^ byte;
            share.push(acc);
        }
    }
    Ok(shares)
}

/// Reconstructs the secret from at least `threshold` distinct shares.
///
/// # Errors
///
/// Returns [`CryptoError::Share`] when the shares are malformed, inconsistent in length,
/// contain `x == 0`, have duplicate `x` coordinates, or fewer than `threshold` shares are given.
pub fn combine_secret(parts: &[Vec<u8>], threshold: u8) -> Result<Vec<u8>, CryptoError> {
    let k = usize::from(threshold);
    if threshold < 2 || parts.len() < k {
        return Err(CryptoError::Share);
    }
    let share_len = parts[0].len();
    if share_len < 2 {
        return Err(CryptoError::Share);
    }
    let mut seen = [false; 256];
    let mut chosen: Vec<&[u8]> = Vec::with_capacity(k);
    for part in parts {
        if part.len() != share_len {
            return Err(CryptoError::Share);
        }
        let x = part[0];
        if x == 0 {
            return Err(CryptoError::Share);
        }
        if seen[usize::from(x)] {
            continue;
        }
        seen[usize::from(x)] = true;
        chosen.push(part.as_slice());
        if chosen.len() == k {
            break;
        }
    }
    if chosen.len() < k {
        return Err(CryptoError::Share);
    }

    // Precompute Lagrange basis coefficients at x = 0 for each share.
    let mut basis = vec![0u8; k];
    for (i, part_i) in chosen.iter().enumerate() {
        let xi = part_i[0];
        let mut num = 1u8;
        let mut den = 1u8;
        for (j, part_j) in chosen.iter().enumerate() {
            if i == j {
                continue;
            }
            let xj = part_j[0];
            num = gf_mul(num, xj);
            den = gf_mul(den, xj ^ xi);
        }
        basis[i] = gf_mul(num, gf_inv(den));
    }

    let secret_len = share_len - 1;
    let mut out = vec![0u8; secret_len];
    for (byte_idx, slot) in out.iter_mut().enumerate() {
        let mut acc = 0u8;
        for (i, part) in chosen.iter().enumerate() {
            acc ^= gf_mul(part[1 + byte_idx], basis[i]);
        }
        *slot = acc;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{combine_secret, gf_inv, gf_mul, split_secret};

    #[test]
    fn gf256_inverses_are_exact() {
        for a in 1u8..=255 {
            assert_eq!(gf_mul(a, gf_inv(a)), 1);
        }
        assert_eq!(gf_inv(0), 0);
    }

    #[test]
    fn two_of_three_shares_rebuild_the_secret() {
        let secret = b"device-unlock-key-32-bytes-long!";
        let shares = split_secret(secret, 2, 3).unwrap();
        assert_eq!(combine_secret(&shares[..2], 2).unwrap(), secret);
        assert_eq!(
            combine_secret(&[shares[0].clone(), shares[2].clone()], 2).unwrap(),
            secret
        );
        assert_eq!(
            combine_secret(&[shares[1].clone(), shares[2].clone()], 2).unwrap(),
            secret
        );
        assert!(combine_secret(&shares[..1], 2).is_err());
        let mut bad = shares[0].clone();
        bad[1] ^= 0xff;
        let tampered = combine_secret(&[bad, shares[1].clone()], 2).unwrap();
        assert_ne!(tampered, secret);
        assert!(combine_secret(&[vec![1]], 2).is_err());
    }

    #[test]
    fn rejects_duplicate_zero_and_mismatched_shares() {
        let shares = split_secret(b"hello world", 3, 5).unwrap();
        assert_eq!(combine_secret(&shares[2..5], 3).unwrap(), b"hello world");
        assert!(
            combine_secret(
                &[shares[0].clone(), shares[0].clone(), shares[1].clone()],
                3
            )
            .is_err()
        );
        let mut zero_x = shares[0].clone();
        zero_x[0] = 0;
        assert!(combine_secret(&[zero_x, shares[1].clone(), shares[2].clone()], 3).is_err());
        let mut short = shares[0].clone();
        short.pop();
        assert!(combine_secret(&[short, shares[1].clone(), shares[2].clone()], 3).is_err());
    }
}
