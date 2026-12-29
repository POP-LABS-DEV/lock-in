//! OpenVPN's legacy TLS 1.0 key-method-2 data-channel key schedule.

use hmac::digest::KeyInit;
use hmac::{Hmac, Mac};
use md5::Md5;
use sha1::Sha1;
use zeroize::{Zeroize, Zeroizing};

/// Client contribution to a key-method-2 exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientKeySource {
    pub pre_master: [u8; 48],
    pub random1: [u8; 32],
    pub random2: [u8; 32],
}

impl Drop for ClientKeySource {
    fn drop(&mut self) {
        self.pre_master.zeroize();
    }
}

/// Server contribution to a key-method-2 exchange.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerKeySource {
    pub random1: [u8; 32],
    pub random2: [u8; 32],
}

/// Derive the OpenVPN 256-byte key block using the protocol's TLS 1.0 PRF.
///
/// OpenVPN uses `client_sid || server_sid` in the key expansion seed. The
/// control channel session IDs therefore must be supplied in client/server
/// order, independent of which side calls this function.
pub fn derive_key_block(
    client: &ClientKeySource,
    server: &ServerKeySource,
    client_sid: &[u8; 8],
    server_sid: &[u8; 8],
) -> [u8; 256] {
    let mut master_seed = Vec::with_capacity(96);
    master_seed.extend_from_slice(b"OpenVPN master secret");
    master_seed.extend_from_slice(&client.random1);
    master_seed.extend_from_slice(&server.random1);
    let master = Zeroizing::new(tls10_prf(&client.pre_master, &master_seed, 48));

    let mut key_seed = Vec::with_capacity(122);
    key_seed.extend_from_slice(b"OpenVPN key expansion");
    key_seed.extend_from_slice(&client.random2);
    key_seed.extend_from_slice(&server.random2);
    key_seed.extend_from_slice(client_sid);
    key_seed.extend_from_slice(server_sid);
    let block = Zeroizing::new(tls10_prf(&master, &key_seed, 256));
    let mut result = [0u8; 256];
    result.copy_from_slice(&block);
    result
}

fn tls10_prf(secret: &[u8], seed: &[u8], length: usize) -> Vec<u8> {
    let half = secret.len().div_ceil(2);
    let md5_secret = &secret[..half];
    let sha1_secret = &secret[secret.len() - half..];
    let md5 = Zeroizing::new(p_hash_md5(md5_secret, seed, length));
    let sha1 = Zeroizing::new(p_hash_sha1(sha1_secret, seed, length));
    md5.iter().zip(sha1.iter()).map(|(a, b)| a ^ b).collect()
}

fn p_hash_md5(secret: &[u8], seed: &[u8], length: usize) -> Vec<u8> {
    let mut a = hmac_md5(secret, seed);
    let mut output = Vec::with_capacity(length);
    while output.len() < length {
        let mut input = Vec::with_capacity(a.len() + seed.len());
        input.extend_from_slice(&a);
        input.extend_from_slice(seed);
        output.extend_from_slice(&hmac_md5(secret, &input));
        input.zeroize();
        a = hmac_md5(secret, &a);
    }
    output.truncate(length);
    a.zeroize();
    output
}

fn p_hash_sha1(secret: &[u8], seed: &[u8], length: usize) -> Vec<u8> {
    let mut a = hmac_sha1(secret, seed);
    let mut output = Vec::with_capacity(length);
    while output.len() < length {
        let mut input = Vec::with_capacity(a.len() + seed.len());
        input.extend_from_slice(&a);
        input.extend_from_slice(seed);
        output.extend_from_slice(&hmac_sha1(secret, &input));
        input.zeroize();
        a = hmac_sha1(secret, &a);
    }
    output.truncate(length);
    a.zeroize();
    output
}

fn hmac_md5(key: &[u8], bytes: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Md5>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(bytes);
    mac.finalize().into_bytes().to_vec()
}

fn hmac_sha1(key: &[u8], bytes: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(bytes);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_method_2_is_deterministic_and_binds_both_session_ids() {
        let client = ClientKeySource {
            pre_master: [1; 48],
            random1: [2; 32],
            random2: [3; 32],
        };
        let server = ServerKeySource {
            random1: [4; 32],
            random2: [5; 32],
        };
        let client_sid = [6; 8];
        let server_sid = [7; 8];
        let result = derive_key_block(&client, &server, &client_sid, &server_sid);
        assert_eq!(result.len(), 256);
        assert_eq!(
            result,
            derive_key_block(&client, &server, &client_sid, &server_sid)
        );
        assert_ne!(
            result,
            derive_key_block(&client, &server, &client_sid, &[8; 8])
        );
    }
}
