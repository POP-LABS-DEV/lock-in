//! AEAD data channel cryptography (AES-256-GCM and ChaCha20-Poly1305) for OpenVPN.

use ring::aead::{AES_256_GCM, Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use thiserror::Error;

use super::frame::{AntiReplayWindow, DataPacketV2, FrameError, Opcode};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DataCryptoError {
    #[error("unsupported cipher: {0}")]
    UnsupportedCipher(String),
    #[error("encryption failure")]
    EncryptionFailed,
    #[error("decryption failure / auth tag verification failed")]
    DecryptionFailed,
    #[error("replay detected: packet id {0}")]
    ReplayDetected(u32),
    #[error("packet id exhausted; rekey required")]
    RekeyRequired,
    #[error("packet key id or peer id does not match this session")]
    SessionMismatch,
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataCipher {
    Aes256Gcm,
    ChaCha20Poly1305,
}

impl DataCipher {
    pub fn from_str_name(name: &str) -> Result<Self, DataCryptoError> {
        let normalized = name.trim().to_uppercase();
        match normalized.as_str() {
            "AES-256-GCM" | "AES256-GCM" => Ok(Self::Aes256Gcm),
            "CHACHA20-POLY1305" => Ok(Self::ChaCha20Poly1305),
            _ => Err(DataCryptoError::UnsupportedCipher(name.to_string())),
        }
    }
}

/// OpenVPN AEAD nonce: 32-bit packet ID followed by the 64-bit implicit IV.
pub fn derive_aead_nonce(implicit_iv: &[u8; 8], packet_id: u32) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..4].copy_from_slice(&packet_id.to_be_bytes());
    nonce[4..].copy_from_slice(implicit_iv);
    nonce
}

/// Computes Additional Authenticated Data (AAD) for `P_DATA_V2`.
/// Layout: `[Opcode/KeyID (1)] [Peer ID (3)] [Packet ID (4)]` (8 bytes total).
pub fn compute_aead_aad_v2(opcode_byte: u8, peer_id: &[u8; 3], packet_id: u32) -> [u8; 8] {
    let mut aad = [0u8; 8];
    aad[0] = opcode_byte;
    aad[1..4].copy_from_slice(peer_id);
    aad[4..8].copy_from_slice(&packet_id.to_be_bytes());
    aad
}

/// OpenVPN Data Channel session crypto context.
pub struct DataChannelCrypto {
    cipher: DataCipher,
    key_id: u8,
    peer_id: [u8; 3],
    encrypt_key: LessSafeKey,
    decrypt_key: LessSafeKey,
    encrypt_iv: [u8; 8],
    decrypt_iv: [u8; 8],
    outbound_packet_id: u32,
    replay_window: AntiReplayWindow,
}

impl DataChannelCrypto {
    pub fn new(
        cipher: DataCipher,
        key_id: u8,
        peer_id: [u8; 3],
        encrypt_key_bytes: &[u8; 32],
        decrypt_key_bytes: &[u8; 32],
        encrypt_iv: [u8; 8],
        decrypt_iv: [u8; 8],
    ) -> Result<Self, DataCryptoError> {
        let algorithm = match cipher {
            DataCipher::Aes256Gcm => &AES_256_GCM,
            DataCipher::ChaCha20Poly1305 => &CHACHA20_POLY1305,
        };

        let unbound_enc = UnboundKey::new(algorithm, encrypt_key_bytes)
            .map_err(|_| DataCryptoError::EncryptionFailed)?;
        let unbound_dec = UnboundKey::new(algorithm, decrypt_key_bytes)
            .map_err(|_| DataCryptoError::DecryptionFailed)?;

        let encrypt_key = LessSafeKey::new(unbound_enc);
        let decrypt_key = LessSafeKey::new(unbound_dec);

        Ok(Self {
            cipher,
            key_id,
            peer_id,
            encrypt_key,
            decrypt_key,
            encrypt_iv,
            decrypt_iv,
            outbound_packet_id: 1,
            replay_window: AntiReplayWindow::new(),
        })
    }

    /// Encrypts an outgoing IPv4/IPv6 packet into `DataPacketV2`.
    pub fn encrypt_v2(
        &mut self,
        plaintext_ip_packet: &[u8],
    ) -> Result<DataPacketV2, DataCryptoError> {
        // Stop before the 32-bit packet id wraps and reuses an AEAD nonce.
        if self.outbound_packet_id >= u32::MAX - 1024 {
            return Err(DataCryptoError::RekeyRequired);
        }
        let packet_id = self.outbound_packet_id;
        self.outbound_packet_id = self
            .outbound_packet_id
            .checked_add(1)
            .ok_or(DataCryptoError::RekeyRequired)?;

        let opcode_byte = Opcode::DataV2.encode_header(self.key_id);
        let aad = compute_aead_aad_v2(opcode_byte, &self.peer_id, packet_id);
        let nonce_bytes = derive_aead_nonce(&self.encrypt_iv, packet_id);
        let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes)
            .map_err(|_| DataCryptoError::EncryptionFailed)?;

        let mut in_out = plaintext_ip_packet.to_vec();
        let tag = self
            .encrypt_key
            .seal_in_place_separate_tag(nonce, Aad::from(&aad), &mut in_out)
            .map_err(|_| DataCryptoError::EncryptionFailed)?;

        let mut tag_bytes = [0u8; 16];
        tag_bytes.copy_from_slice(tag.as_ref());

        Ok(DataPacketV2 {
            key_id: self.key_id,
            peer_id: self.peer_id,
            packet_id,
            tag: tag_bytes,
            ciphertext: in_out,
        })
    }

    /// Decrypts an incoming `DataPacketV2` into raw IPv4/IPv6 plaintext after anti-replay validation.
    pub fn decrypt_v2(&mut self, packet: &DataPacketV2) -> Result<Vec<u8>, DataCryptoError> {
        if packet.key_id != self.key_id || packet.peer_id != self.peer_id {
            return Err(DataCryptoError::SessionMismatch);
        }

        // 2. AAD reconstruction
        let opcode_byte = Opcode::DataV2.encode_header(packet.key_id);
        let aad = compute_aead_aad_v2(opcode_byte, &packet.peer_id, packet.packet_id);

        // 3. Nonce derivation
        let nonce_bytes = derive_aead_nonce(&self.decrypt_iv, packet.packet_id);
        let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes)
            .map_err(|_| DataCryptoError::DecryptionFailed)?;

        // 4. In-place AEAD open
        let mut in_out = packet.ciphertext.clone();
        in_out.extend_from_slice(&packet.tag);

        let decrypted = self
            .decrypt_key
            .open_in_place(nonce, Aad::from(&aad), &mut in_out)
            .map_err(|_| DataCryptoError::DecryptionFailed)?;

        // Authenticate before updating the replay window so forged packets
        // cannot advance it and discard valid in-flight traffic.
        if !self.replay_window.check_and_update(packet.packet_id) {
            return Err(DataCryptoError::ReplayDetected(packet.packet_id));
        }

        Ok(decrypted.to_vec())
    }

    pub fn cipher(&self) -> DataCipher {
        self.cipher
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openvpn_aead_nonce_is_packet_id_then_implicit_iv() {
        assert_eq!(
            derive_aead_nonce(&[1, 2, 3, 4, 5, 6, 7, 8], 0x090a0b0c),
            [9, 10, 11, 12, 1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn test_aead_aes_256_gcm_encrypt_decrypt_roundtrip() {
        let enc_k = [0x55u8; 32];
        let dec_k = [0x55u8; 32];
        let iv = [0xAAu8; 8];
        let peer_id = [0x01, 0x02, 0x03];

        let mut client =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 1, peer_id, &enc_k, &dec_k, iv, iv)
                .expect("init ok");

        let mut server =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 1, peer_id, &dec_k, &enc_k, iv, iv)
                .expect("init ok");

        let plaintext = b"IPv4 packet payload with test data";
        let encrypted_packet = client.encrypt_v2(plaintext).expect("encrypt ok");
        assert_eq!(encrypted_packet.packet_id, 1);

        let decrypted = server.decrypt_v2(&encrypted_packet).expect("decrypt ok");
        assert_eq!(&decrypted[..], plaintext);

        // Replay of same packet must be rejected
        assert_eq!(
            server.decrypt_v2(&encrypted_packet).unwrap_err(),
            DataCryptoError::ReplayDetected(1)
        );
    }

    #[test]
    fn test_aead_chacha20_poly1305_roundtrip() {
        let enc_k = [0x11u8; 32];
        let dec_k = [0x11u8; 32];
        let iv = [0x77u8; 8];
        let peer_id = [0xAA, 0xBB, 0xCC];

        let mut client = DataChannelCrypto::new(
            DataCipher::ChaCha20Poly1305,
            0,
            peer_id,
            &enc_k,
            &dec_k,
            iv,
            iv,
        )
        .unwrap();

        let mut server = DataChannelCrypto::new(
            DataCipher::ChaCha20Poly1305,
            0,
            peer_id,
            &dec_k,
            &enc_k,
            iv,
            iv,
        )
        .unwrap();

        let plaintext = b"ChaCha20 Poly1305 safe payload";
        let pkt = client.encrypt_v2(plaintext).unwrap();
        let dec = server.decrypt_v2(&pkt).unwrap();
        assert_eq!(&dec[..], plaintext);
    }

    #[test]
    fn test_tampered_ciphertext_fails_auth() {
        let key = [0x88u8; 32];
        let iv = [0x99u8; 8];
        let mut client =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 2, [1, 2, 3], &key, &key, iv, iv)
                .unwrap();

        let mut server =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 2, [1, 2, 3], &key, &key, iv, iv)
                .unwrap();

        let mut pkt = client.encrypt_v2(b"secret").unwrap();
        // Tamper ciphertext
        pkt.ciphertext[0] ^= 0xFF;

        assert_eq!(
            server.decrypt_v2(&pkt).unwrap_err(),
            DataCryptoError::DecryptionFailed
        );
    }
}
