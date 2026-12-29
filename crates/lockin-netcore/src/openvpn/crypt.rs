//! TLS-Crypt, TLS-Crypt-v2, and tls-auth for the OpenVPN control channel.

use aes::Aes256;
use aes::cipher::{BlockEncrypt, KeyInit};
use base64::Engine;
use ring::hmac;
use thiserror::Error;

use super::frame::{AntiReplayWindow, FrameError, Opcode};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptError {
    #[error("crypt buffer too short: {0} bytes (expected >= {1})")]
    BufferTooShort(usize, usize),
    #[error("HMAC authentication verification failed")]
    HmacVerificationFailed,
    #[error("invalid key length: {0} (expected 256 bytes for tls-crypt)")]
    InvalidKeyLength(usize),
    #[error("packet ID mismatch in decrypted payload")]
    PacketIdMismatch,
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
    #[error("invalid base64 key encoding")]
    InvalidBase64,
    #[error("tls-crypt-v2 client key is not a wrapped key")]
    InvalidTlsCryptV2,
    #[error("tls-auth replay: packet id {0}")]
    ReplayDetected(u32),
    #[error("unsupported tls-auth digest '{0}'")]
    UnsupportedDigest(String),
    #[error("tls-auth static key is unusable ({0})")]
    InvalidTlsAuthKey(String),
}

/// Constant-time slice comparison.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// AES-256-CTR encrypt / decrypt (CTR is symmetric).
pub fn aes_256_ctr_crypt(key: &[u8; 32], iv: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let cipher = Aes256::new_from_slice(key).expect("32 bytes is valid AES-256 key");
    let mut counter = *iv;
    let mut output = Vec::with_capacity(data.len());

    for chunk in data.chunks(16) {
        let mut block = counter.into();
        cipher.encrypt_block(&mut block);

        for (b, k) in chunk.iter().zip(block.iter()) {
            output.push(b ^ k);
        }

        // Increment 128-bit counter (big-endian)
        for b in counter.iter_mut().rev() {
            *b = b.wrapping_add(1);
            if *b != 0 {
                break;
            }
        }
    }

    output
}

/// Directional key set for TLS-Crypt (128 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsCryptDirectionKey {
    pub cipher_key: [u8; 32],
    pub hmac_key: [u8; 32],
    pub salt: [u8; 64],
}

impl TlsCryptDirectionKey {
    pub fn from_slice(bytes: &[u8]) -> Result<Self, CryptError> {
        if bytes.len() < 128 {
            return Err(CryptError::InvalidKeyLength(bytes.len()));
        }
        let mut cipher_key = [0u8; 32];
        cipher_key.copy_from_slice(&bytes[0..32]);

        let mut hmac_key = [0u8; 32];
        hmac_key.copy_from_slice(&bytes[32..64]);

        let mut salt = [0u8; 64];
        salt.copy_from_slice(&bytes[64..128]);

        Ok(Self {
            cipher_key,
            hmac_key,
            salt,
        })
    }
}

/// 2048-bit (256 bytes) static key for TLS-Crypt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsCryptKey {
    pub client_write: TlsCryptDirectionKey,
    pub server_write: TlsCryptDirectionKey,
}

impl TlsCryptKey {
    /// Creates a TLS-Crypt key from 256 raw bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CryptError> {
        if bytes.len() != 256 {
            return Err(CryptError::InvalidKeyLength(bytes.len()));
        }
        let client_write = TlsCryptDirectionKey::from_slice(&bytes[0..128])?;
        let server_write = TlsCryptDirectionKey::from_slice(&bytes[128..256])?;
        Ok(Self {
            client_write,
            server_write,
        })
    }

    /// Parses key from hex string (512 hex chars).
    pub fn from_hex(hex: &str) -> Result<Self, CryptError> {
        let cleaned: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
        if cleaned.len() != 512 {
            return Err(CryptError::InvalidKeyLength(cleaned.len() / 2));
        }
        let bytes = (0..cleaned.len())
            .step_by(2)
            .map(|i| {
                u8::from_str_radix(&cleaned[i..i + 2], 16).map_err(|_| CryptError::InvalidBase64)
            })
            .collect::<Result<Vec<u8>, CryptError>>()?;
        Self::from_bytes(&bytes)
    }

    /// Wraps an outgoing client control packet with TLS-Crypt.
    ///
    /// Packet layout:
    /// `[Opcode/KeyID (1)] [Session ID (8)] [Packet ID (4)] [HMAC (32)] [AES-CTR Ciphertext]`
    pub fn wrap_client_packet(
        &self,
        opcode: Opcode,
        key_id: u8,
        session_id: &[u8; 8],
        packet_id: u32,
        payload: &[u8],
    ) -> Vec<u8> {
        self.wrap_packet(
            &self.client_write,
            opcode,
            key_id,
            session_id,
            packet_id,
            payload,
        )
    }

    /// Unwraps an incoming server control packet with TLS-Crypt.
    pub fn unwrap_server_packet(&self, bytes: &[u8]) -> Result<DecryptedControl, CryptError> {
        self.unwrap_packet(&self.server_write, bytes)
    }

    fn wrap_packet(
        &self,
        dir_key: &TlsCryptDirectionKey,
        opcode: Opcode,
        key_id: u8,
        session_id: &[u8; 8],
        packet_id: u32,
        payload: &[u8],
    ) -> Vec<u8> {
        let header_byte = opcode.encode_header(key_id);
        let pid_be = packet_id.to_be_bytes();

        // Derive IV from HMAC(hmac_key, session_id || pid || salt)
        let iv = {
            let hmac_k = hmac::Key::new(hmac::HMAC_SHA256, &dir_key.hmac_key);
            let mut ctx = hmac::Context::with_key(&hmac_k);
            ctx.update(session_id);
            ctx.update(&pid_be);
            ctx.update(&dir_key.salt);
            let tag = ctx.sign();
            let mut iv_bytes = [0u8; 16];
            iv_bytes.copy_from_slice(&tag.as_ref()[..16]);
            iv_bytes
        };

        // Plaintext to encrypt: Packet ID || Payload
        let mut to_encrypt = Vec::with_capacity(4 + payload.len());
        to_encrypt.extend_from_slice(&pid_be);
        to_encrypt.extend_from_slice(payload);

        let ciphertext = aes_256_ctr_crypt(&dir_key.cipher_key, &iv, &to_encrypt);

        // Compute HMAC over: header_byte || session_id || pid || ciphertext
        let tag = {
            let hmac_k = hmac::Key::new(hmac::HMAC_SHA256, &dir_key.hmac_key);
            let mut ctx = hmac::Context::with_key(&hmac_k);
            ctx.update(&[header_byte]);
            ctx.update(session_id);
            ctx.update(&pid_be);
            ctx.update(&ciphertext);
            ctx.sign()
        };

        let mut out = Vec::with_capacity(1 + 8 + 4 + 32 + ciphertext.len());
        out.push(header_byte);
        out.extend_from_slice(session_id);
        out.extend_from_slice(&pid_be);
        out.extend_from_slice(tag.as_ref());
        out.extend_from_slice(&ciphertext);
        out
    }

    fn unwrap_packet(
        &self,
        dir_key: &TlsCryptDirectionKey,
        bytes: &[u8],
    ) -> Result<DecryptedControl, CryptError> {
        const MIN_LEN: usize = 1 + 8 + 4 + 32; // 45 bytes
        if bytes.len() < MIN_LEN {
            return Err(CryptError::BufferTooShort(bytes.len(), MIN_LEN));
        }

        let header_byte = bytes[0];
        let (opcode, key_id) = Opcode::parse_header(header_byte)?;

        let mut session_id = [0u8; 8];
        session_id.copy_from_slice(&bytes[1..9]);

        let mut pid_be = [0u8; 4];
        pid_be.copy_from_slice(&bytes[9..13]);
        let packet_id = u32::from_be_bytes(pid_be);

        let expected_tag = &bytes[13..45];
        let ciphertext = &bytes[45..];

        // 1. Verify HMAC first!
        let hmac_k = hmac::Key::new(hmac::HMAC_SHA256, &dir_key.hmac_key);
        let mut ctx = hmac::Context::with_key(&hmac_k);
        ctx.update(&[header_byte]);
        ctx.update(&session_id);
        ctx.update(&pid_be);
        ctx.update(ciphertext);
        let calculated_tag = ctx.sign();
        if !constant_time_eq(calculated_tag.as_ref(), expected_tag) {
            return Err(CryptError::HmacVerificationFailed);
        }

        // 2. Derive IV
        let iv = {
            let mut iv_ctx = hmac::Context::with_key(&hmac_k);
            iv_ctx.update(&session_id);
            iv_ctx.update(&pid_be);
            iv_ctx.update(&dir_key.salt);
            let tag = iv_ctx.sign();
            let mut iv_bytes = [0u8; 16];
            iv_bytes.copy_from_slice(&tag.as_ref()[..16]);
            iv_bytes
        };

        // 3. Decrypt ciphertext
        let decrypted = aes_256_ctr_crypt(&dir_key.cipher_key, &iv, ciphertext);
        if decrypted.len() < 4 {
            return Err(CryptError::BufferTooShort(decrypted.len(), 4));
        }

        // 4. Verify packet ID matches
        let dec_pid = u32::from_be_bytes([decrypted[0], decrypted[1], decrypted[2], decrypted[3]]);
        if dec_pid != packet_id {
            return Err(CryptError::PacketIdMismatch);
        }

        let payload = decrypted[4..].to_vec();

        Ok(DecryptedControl {
            opcode,
            key_id,
            session_id,
            packet_id,
            payload,
        })
    }
}

/// Decrypted control packet contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecryptedControl {
    pub opcode: Opcode,
    pub key_id: u8,
    pub session_id: [u8; 8],
    pub packet_id: u32,
    pub payload: Vec<u8>,
}

/// TLS-Crypt-v2 client wrapped key representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsCryptV2ClientKey {
    pub metadata_blob: Vec<u8>,
    pub client_key: TlsCryptKey,
}

impl TlsCryptV2ClientKey {
    pub fn new(metadata_blob: Vec<u8>, client_key: TlsCryptKey) -> Self {
        Self {
            metadata_blob,
            client_key,
        }
    }
}

const TLS_CRYPT_V2_KEY_LEN: usize = 256;
const TLS_CRYPT_V2_TAG_LEN: usize = 32;

/// OpenVPN `struct key`: cipher material in the first 32 bytes, HMAC-SHA256 at offset 64.
fn direction_from_openvpn_key(half: &[u8]) -> Result<TlsCryptDirectionKey, CryptError> {
    if half.len() < 96 {
        return Err(CryptError::InvalidKeyLength(half.len()));
    }
    let mut cipher_key = [0u8; 32];
    cipher_key.copy_from_slice(&half[0..32]);
    let mut hmac_key = [0u8; 32];
    hmac_key.copy_from_slice(&half[64..96]);
    Ok(TlsCryptDirectionKey {
        cipher_key,
        hmac_key,
        salt: [0u8; 64],
    })
}

/// Client `Kc` loaded with `KEY_DIRECTION_INVERSE`: encrypt with the second half.
pub fn tls_crypt_v2_client_key(kc: &[u8]) -> Result<TlsCryptKey, CryptError> {
    if kc.len() != TLS_CRYPT_V2_KEY_LEN {
        return Err(CryptError::InvalidKeyLength(kc.len()));
    }
    Ok(TlsCryptKey {
        client_write: direction_from_openvpn_key(&kc[128..256])?,
        server_write: direction_from_openvpn_key(&kc[..128])?,
    })
}

/// Wraps `Kc || metadata` the way OpenVPN 2.6 `tls_crypt_v2_wrap_client_key` does.
///
/// `server_key` is one 128-byte `struct key`. The result is `tag || ciphertext || net_len`.
pub fn wrap_tls_crypt_v2_client_key(
    server_key: &[u8],
    client_key: &[u8],
    metadata: &[u8],
) -> Result<Vec<u8>, CryptError> {
    if client_key.len() != TLS_CRYPT_V2_KEY_LEN {
        return Err(CryptError::InvalidKeyLength(client_key.len()));
    }
    let server = direction_from_openvpn_key(server_key)?;
    let net_len = u16::try_from(TLS_CRYPT_V2_KEY_LEN + metadata.len() + TLS_CRYPT_V2_TAG_LEN + 2)
        .map_err(|_| CryptError::InvalidTlsCryptV2)?;
    let net_len_bytes = net_len.to_be_bytes();
    let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, &server.hmac_key);
    let mut ctx = hmac::Context::with_key(&hmac_key);
    ctx.update(&net_len_bytes);
    ctx.update(client_key);
    ctx.update(metadata);
    let tag = ctx.sign();
    let mut iv = [0u8; 16];
    iv.copy_from_slice(&tag.as_ref()[..16]);
    let mut plaintext = Vec::with_capacity(TLS_CRYPT_V2_KEY_LEN + metadata.len());
    plaintext.extend_from_slice(client_key);
    plaintext.extend_from_slice(metadata);
    let ciphertext = aes_256_ctr_crypt(&server.cipher_key, &iv, &plaintext);
    let mut wrapped = Vec::with_capacity(usize::from(net_len));
    wrapped.extend_from_slice(tag.as_ref());
    wrapped.extend_from_slice(&ciphertext);
    wrapped.extend_from_slice(&net_len_bytes);
    Ok(wrapped)
}

/// Unwraps a WKc produced by [`wrap_tls_crypt_v2_client_key`].
pub fn unwrap_tls_crypt_v2_client_key(
    server_key: &[u8],
    wrapped: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), CryptError> {
    if wrapped.len() < TLS_CRYPT_V2_TAG_LEN + 2 {
        return Err(CryptError::BufferTooShort(
            wrapped.len(),
            TLS_CRYPT_V2_TAG_LEN + 2,
        ));
    }
    let net_len = usize::from(u16::from_be_bytes([
        wrapped[wrapped.len() - 2],
        wrapped[wrapped.len() - 1],
    ]));
    if net_len != wrapped.len() {
        return Err(CryptError::InvalidTlsCryptV2);
    }
    let server = direction_from_openvpn_key(server_key)?;
    let tag = &wrapped[..TLS_CRYPT_V2_TAG_LEN];
    let ciphertext = &wrapped[TLS_CRYPT_V2_TAG_LEN..wrapped.len() - 2];
    let mut iv = [0u8; 16];
    iv.copy_from_slice(&tag[..16]);
    let plaintext = aes_256_ctr_crypt(&server.cipher_key, &iv, ciphertext);
    if plaintext.len() < TLS_CRYPT_V2_KEY_LEN {
        return Err(CryptError::InvalidTlsCryptV2);
    }
    let (client_key, metadata) = plaintext.split_at(TLS_CRYPT_V2_KEY_LEN);
    let net_len_bytes = (net_len as u16).to_be_bytes();
    let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, &server.hmac_key);
    let mut ctx = hmac::Context::with_key(&hmac_key);
    ctx.update(&net_len_bytes);
    ctx.update(client_key);
    ctx.update(metadata);
    let expected = ctx.sign();
    if !constant_time_eq(tag, expected.as_ref()) {
        return Err(CryptError::HmacVerificationFailed);
    }
    Ok((client_key.to_vec(), metadata.to_vec()))
}

/// Loads a client key file: PEM or base64 of `Kc (256) || WKc`.
pub fn load_tls_crypt_v2_client_key(text: &str) -> Result<(TlsCryptKey, Vec<u8>), CryptError> {
    let mut encoded = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("-----") || line.starts_with('#') {
            continue;
        }
        encoded.push_str(line);
    }
    if encoded.is_empty() {
        return Err(CryptError::InvalidTlsCryptV2);
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .map_err(|_| CryptError::InvalidBase64)?;
    if raw.len() < TLS_CRYPT_V2_KEY_LEN + TLS_CRYPT_V2_TAG_LEN + 2 {
        return Err(CryptError::InvalidTlsCryptV2);
    }
    let wrapped = raw[TLS_CRYPT_V2_KEY_LEN..].to_vec();
    let net_len = usize::from(u16::from_be_bytes([
        wrapped[wrapped.len() - 2],
        wrapped[wrapped.len() - 1],
    ]));
    if net_len != wrapped.len() {
        return Err(CryptError::InvalidTlsCryptV2);
    }
    let key = tls_crypt_v2_client_key(&raw[..TLS_CRYPT_V2_KEY_LEN])?;
    Ok((key, wrapped))
}

const CONTROL_HEADER_LEN: usize = 1 + 8;
const TLS_AUTH_REPLAY_LEN: usize = 8;
const STATIC_KEY_LEN: usize = 256;
const STATIC_KEY_HALF: usize = 128;
const HMAC_SLOT_OFFSET: usize = 64;

/// Digest used for `--tls-auth`. Omitted `auth` is SHA1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsAuthDigest {
    Sha1,
    Sha256,
}

impl TlsAuthDigest {
    fn key_len(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
        }
    }

    fn algorithm(self) -> hmac::Algorithm {
        match self {
            Self::Sha1 => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
            Self::Sha256 => hmac::HMAC_SHA256,
        }
    }

    fn parse(name: Option<&str>) -> Result<Self, CryptError> {
        match name.map(str::trim).filter(|value| !value.is_empty()) {
            None => Ok(Self::Sha1),
            Some(value) if value.eq_ignore_ascii_case("SHA1") => Ok(Self::Sha1),
            Some(value) if value.eq_ignore_ascii_case("SHA256") => Ok(Self::Sha256),
            Some(value) => Err(CryptError::UnsupportedDigest(value.to_owned())),
        }
    }
}

/// `key-direction` for a static key. Omitted is bidirectional.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsAuthDirection {
    /// `key-direction 0`: send with key 0, receive with key 1.
    Normal,
    /// `key-direction 1`: send with key 1, receive with key 0.
    Inverse,
    /// No `key-direction`: both directions use key 0.
    Bidirectional,
}

impl TlsAuthDirection {
    fn from_config(value: Option<u8>) -> Result<Self, CryptError> {
        match value {
            None => Ok(Self::Bidirectional),
            Some(0) => Ok(Self::Normal),
            Some(1) => Ok(Self::Inverse),
            Some(other) => Err(CryptError::InvalidTlsAuthKey(format!(
                "key-direction {other}"
            ))),
        }
    }

    fn indexes(self) -> (usize, usize) {
        match self {
            Self::Normal => (0, 1),
            Self::Inverse => (1, 0),
            Self::Bidirectional => (0, 0),
        }
    }
}

/// OpenVPN `--tls-auth` on the control channel.
///
/// On the wire: opcode, session id, HMAC, packet id, timestamp, then the rest
/// of the control packet. The HMAC covers packet id, timestamp, and the
/// original control packet. A reused packet id is rejected.
#[derive(Debug, Clone)]
pub struct TlsAuth {
    digest: TlsAuthDigest,
    send_key: Vec<u8>,
    recv_key: Vec<u8>,
    replay: AntiReplayWindow,
    next_packet_id: u32,
}

impl TlsAuth {
    /// Loads an inline `<tls-auth>` block.
    ///
    /// `key_direction` is `Some(0)`, `Some(1)`, or `None` for bidirectional.
    /// `auth` is the `auth` digest, or `None` for SHA1.
    pub fn from_profile(
        text: &str,
        key_direction: Option<u8>,
        auth: Option<&str>,
    ) -> Result<Self, CryptError> {
        let key = parse_openvpn_static_key(text)?;
        Self::from_static_key(
            &key,
            TlsAuthDirection::from_config(key_direction)?,
            TlsAuthDigest::parse(auth)?,
        )
    }

    pub fn from_static_key(
        bytes: &[u8],
        direction: TlsAuthDirection,
        digest: TlsAuthDigest,
    ) -> Result<Self, CryptError> {
        if bytes.len() != STATIC_KEY_LEN {
            return Err(CryptError::InvalidTlsAuthKey(format!(
                "{} bytes",
                bytes.len()
            )));
        }
        let (send_index, recv_index) = direction.indexes();
        Ok(Self {
            digest,
            send_key: hmac_material(bytes, send_index, digest.key_len()),
            recv_key: hmac_material(bytes, recv_index, digest.key_len()),
            replay: AntiReplayWindow::new(),
            next_packet_id: 0,
        })
    }

    /// Signs `inner` with an explicit packet id. `inner` starts with the opcode and session id.
    pub fn sign_control(
        &self,
        inner: &[u8],
        packet_id: u32,
        timestamp: u32,
    ) -> Result<Vec<u8>, CryptError> {
        if inner.len() < CONTROL_HEADER_LEN {
            return Err(CryptError::BufferTooShort(inner.len(), CONTROL_HEADER_LEN));
        }
        let tag = hmac_tag(
            self.digest,
            &self.send_key,
            &mac_input(packet_id, timestamp, inner),
        );
        let mut out = Vec::with_capacity(inner.len() + tag.len() + TLS_AUTH_REPLAY_LEN);
        out.extend_from_slice(&inner[..CONTROL_HEADER_LEN]);
        out.extend_from_slice(&tag);
        out.extend_from_slice(&packet_id.to_be_bytes());
        out.extend_from_slice(&timestamp.to_be_bytes());
        out.extend_from_slice(&inner[CONTROL_HEADER_LEN..]);
        Ok(out)
    }

    /// Assigns the next packet id and signs `inner`.
    pub fn wrap_control(&mut self, inner: &[u8], timestamp: u32) -> Result<Vec<u8>, CryptError> {
        self.next_packet_id = self.next_packet_id.wrapping_add(1);
        self.sign_control(inner, self.next_packet_id, timestamp)
    }

    /// Verifies the HMAC and rejects a packet id already seen in the replay window.
    pub fn unwrap_control(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CryptError> {
        let hmac_len = self.digest.key_len();
        let prefix = CONTROL_HEADER_LEN + hmac_len + TLS_AUTH_REPLAY_LEN;
        if bytes.len() < prefix {
            return Err(CryptError::BufferTooShort(bytes.len(), prefix));
        }
        let mut packet_id_bytes = [0u8; 4];
        let mut timestamp_bytes = [0u8; 4];
        let replay_at = CONTROL_HEADER_LEN + hmac_len;
        packet_id_bytes.copy_from_slice(&bytes[replay_at..replay_at + 4]);
        timestamp_bytes.copy_from_slice(&bytes[replay_at + 4..replay_at + 8]);
        let packet_id = u32::from_be_bytes(packet_id_bytes);
        let timestamp = u32::from_be_bytes(timestamp_bytes);

        let mut inner = Vec::with_capacity(CONTROL_HEADER_LEN + bytes.len() - prefix);
        inner.extend_from_slice(&bytes[..CONTROL_HEADER_LEN]);
        inner.extend_from_slice(&bytes[prefix..]);

        let tag = &bytes[CONTROL_HEADER_LEN..replay_at];
        let expected = hmac_tag(
            self.digest,
            &self.recv_key,
            &mac_input(packet_id, timestamp, &inner),
        );
        if !constant_time_eq(tag, &expected) {
            return Err(CryptError::HmacVerificationFailed);
        }
        if !self.replay.check_and_update(packet_id) {
            return Err(CryptError::ReplayDetected(packet_id));
        }
        Ok(inner)
    }
}

fn hmac_material(key: &[u8], index: usize, len: usize) -> Vec<u8> {
    let start = index * STATIC_KEY_HALF + HMAC_SLOT_OFFSET;
    key[start..start + len].to_vec()
}

fn mac_input(packet_id: u32, timestamp: u32, inner: &[u8]) -> Vec<u8> {
    let mut input = Vec::with_capacity(TLS_AUTH_REPLAY_LEN + inner.len());
    input.extend_from_slice(&packet_id.to_be_bytes());
    input.extend_from_slice(&timestamp.to_be_bytes());
    input.extend_from_slice(inner);
    input
}

fn hmac_tag(digest: TlsAuthDigest, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mac_key = hmac::Key::new(digest.algorithm(), key);
    hmac::sign(&mac_key, data).as_ref().to_vec()
}

fn parse_openvpn_static_key(text: &str) -> Result<[u8; STATIC_KEY_LEN], CryptError> {
    let mut hex = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || trimmed.starts_with("-----")
        {
            continue;
        }
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        if !compact.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(CryptError::InvalidTlsAuthKey(
                "static key is not hex".into(),
            ));
        }
        hex.push_str(&compact);
    }
    if hex.len() != STATIC_KEY_LEN * 2 {
        return Err(CryptError::InvalidTlsAuthKey(format!(
            "{} bytes",
            hex.len() / 2
        )));
    }
    let mut key = [0u8; STATIC_KEY_LEN];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16)
            .map_err(|_| CryptError::InvalidTlsAuthKey("static key is not hex".into()))?;
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openvpn::frame::ControlPacket;

    #[test]
    fn test_aes_256_ctr_crypt_roundtrip() {
        let key = [0x42u8; 32];
        let iv = [0x24u8; 16];
        let plaintext =
            b"Antigravity OpenVPN Safe CTR Test Payload that spans multiple 16-byte blocks";

        let ciphertext = aes_256_ctr_crypt(&key, &iv, plaintext);
        assert_ne!(&ciphertext[..], plaintext);

        let decrypted = aes_256_ctr_crypt(&key, &iv, &ciphertext);
        assert_eq!(&decrypted[..], plaintext);
    }

    #[test]
    fn test_tls_crypt_wrap_and_unwrap_roundtrip() {
        let raw_key = vec![0x33u8; 256];
        let tls_crypt = TlsCryptKey::from_bytes(&raw_key).expect("256 bytes valid");

        let session_id = [1, 2, 3, 4, 5, 6, 7, 8];
        let packet_id = 42;
        let payload = b"ClientHello bytes here";

        // Client wraps
        let wrapped =
            tls_crypt.wrap_client_packet(Opcode::ControlV1, 0, &session_id, packet_id, payload);

        // Server-side unwrapping requires server to use client_write key
        let server_view = TlsCryptKey {
            client_write: tls_crypt.server_write.clone(),
            server_write: tls_crypt.client_write.clone(),
        };

        let unwrapped = server_view
            .unwrap_server_packet(&wrapped)
            .expect("unwrap ok");

        assert_eq!(unwrapped.opcode, Opcode::ControlV1);
        assert_eq!(unwrapped.session_id, session_id);
        assert_eq!(unwrapped.packet_id, packet_id);
        assert_eq!(&unwrapped.payload[..], payload);
    }

    #[test]
    fn test_tls_crypt_hmac_tamper_rejected() {
        let raw_key = vec![0x77u8; 256];
        let tls_crypt = TlsCryptKey::from_bytes(&raw_key).unwrap();

        let session_id = [1, 2, 3, 4, 5, 6, 7, 8];
        let mut wrapped =
            tls_crypt.wrap_client_packet(Opcode::ControlV1, 0, &session_id, 1, b"payload");

        // Tamper with ciphertext
        let len = wrapped.len();
        wrapped[len - 1] ^= 0xFF;

        let server_view = TlsCryptKey {
            client_write: tls_crypt.server_write.clone(),
            server_write: tls_crypt.client_write.clone(),
        };

        assert_eq!(
            server_view.unwrap_server_packet(&wrapped).unwrap_err(),
            CryptError::HmacVerificationFailed
        );
    }

    #[test]
    fn tls_crypt_v2_wrap_roundtrip_uses_the_hmac_slot() {
        let mut server = [0u8; 128];
        server[..32].fill(0x11);
        server[32..64].fill(0x22);
        server[64..96].fill(0x33);
        let mut client = [0u8; 256];
        client[..32].fill(0xA1);
        client[64..96].fill(0xA2);
        client[128..160].fill(0xB1);
        client[192..224].fill(0xB2);
        let wrapped = wrap_tls_crypt_v2_client_key(&server, &client, b"user").unwrap();
        let (key, metadata) = unwrap_tls_crypt_v2_client_key(&server, &wrapped).unwrap();
        assert_eq!(key, client);
        assert_eq!(metadata, b"user");
        let mut tampered = wrapped.clone();
        tampered[40] ^= 0x01;
        assert_eq!(
            unwrap_tls_crypt_v2_client_key(&server, &tampered).unwrap_err(),
            CryptError::HmacVerificationFailed
        );
        let loaded_key = tls_crypt_v2_client_key(&client).unwrap();
        assert_eq!(loaded_key.client_write.cipher_key, client[128..160]);
        assert_eq!(loaded_key.client_write.hmac_key, client[192..224]);
        assert_eq!(loaded_key.server_write.hmac_key, client[64..96]);
    }

    fn patterned_key() -> [u8; 256] {
        let mut raw = [0u8; 256];
        for (index, byte) in raw.iter_mut().enumerate() {
            *byte = index as u8;
        }
        raw
    }

    fn sample_control() -> Vec<u8> {
        ControlPacket::new(Opcode::ControlHardResetClientV2, 0, [9; 8], 0).serialize()
    }

    #[test]
    fn tls_auth_direction_0_hmac_matches_the_openvpn_layout() {
        let raw = patterned_key();
        let client =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Normal, TlsAuthDigest::Sha1).unwrap();
        let inner = sample_control();
        let packet_id = 7u32;
        let timestamp = 99u32;
        let wrapped = client.sign_control(&inner, packet_id, timestamp).unwrap();

        let mut mac_input = Vec::new();
        mac_input.extend_from_slice(&packet_id.to_be_bytes());
        mac_input.extend_from_slice(&timestamp.to_be_bytes());
        mac_input.extend_from_slice(&inner);
        let mac_key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &raw[64..84]);
        let tag = hmac::sign(&mac_key, &mac_input);
        assert_eq!(&wrapped[..9], &inner[..9]);
        assert_eq!(&wrapped[9..29], tag.as_ref());
        assert_eq!(&wrapped[29..33], &packet_id.to_be_bytes());
        assert_eq!(&wrapped[33..37], &timestamp.to_be_bytes());
        assert_eq!(&wrapped[37..], &inner[9..]);

        let mut server =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Inverse, TlsAuthDigest::Sha1).unwrap();
        assert_eq!(server.unwrap_control(&wrapped).unwrap(), inner);

        let mut unused = raw;
        unused[84] ^= 0xff;
        let same = TlsAuth::from_static_key(&unused, TlsAuthDirection::Normal, TlsAuthDigest::Sha1)
            .unwrap();
        assert_eq!(
            same.sign_control(&inner, packet_id, timestamp).unwrap(),
            wrapped
        );

        let mut wrong_peer =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Normal, TlsAuthDigest::Sha1).unwrap();
        assert_eq!(
            wrong_peer.unwrap_control(&wrapped).unwrap_err(),
            CryptError::HmacVerificationFailed
        );
    }

    #[test]
    fn tls_auth_direction_1_uses_the_second_hmac_slot() {
        let raw = patterned_key();
        let mut client =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Inverse, TlsAuthDigest::Sha256)
                .unwrap();
        let mut server =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Normal, TlsAuthDigest::Sha256)
                .unwrap();
        let inner = sample_control();
        let wrapped = client.wrap_control(&inner, 42).unwrap();
        assert_eq!(server.unwrap_control(&wrapped).unwrap(), inner);

        let mut unused = raw;
        unused[192 + 32] ^= 0xff;
        let same =
            TlsAuth::from_static_key(&unused, TlsAuthDirection::Inverse, TlsAuthDigest::Sha256)
                .unwrap();
        assert_eq!(same.sign_control(&inner, 1, 42).unwrap(), wrapped);

        let mut used = raw;
        used[192] ^= 0xff;
        let changed =
            TlsAuth::from_static_key(&used, TlsAuthDirection::Inverse, TlsAuthDigest::Sha256)
                .unwrap();
        assert_ne!(changed.sign_control(&inner, 1, 42).unwrap(), wrapped);
    }

    #[test]
    fn tls_auth_bidirectional_uses_the_first_hmac_slot_both_ways() {
        let raw = patterned_key();
        let mut sender =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Bidirectional, TlsAuthDigest::Sha1)
                .unwrap();
        let mut receiver =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Bidirectional, TlsAuthDigest::Sha1)
                .unwrap();
        let inner = sample_control();
        let wrapped = sender.wrap_control(&inner, 7).unwrap();
        assert_eq!(receiver.unwrap_control(&wrapped).unwrap(), inner);

        let mut unused = raw;
        unused[192] ^= 0xff;
        let same = TlsAuth::from_static_key(
            &unused,
            TlsAuthDirection::Bidirectional,
            TlsAuthDigest::Sha1,
        )
        .unwrap();
        assert_eq!(same.sign_control(&inner, 1, 7).unwrap(), wrapped);
    }

    #[test]
    fn tls_auth_bad_hmac_is_dropped() {
        let raw = patterned_key();
        let mut client =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Normal, TlsAuthDigest::Sha1).unwrap();
        let mut server =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Inverse, TlsAuthDigest::Sha1).unwrap();
        let inner = sample_control();
        let mut wrapped = client.wrap_control(&inner, 9).unwrap();
        wrapped[9] ^= 0xff;
        assert_eq!(
            server.unwrap_control(&wrapped).unwrap_err(),
            CryptError::HmacVerificationFailed
        );
        let good = client.wrap_control(&inner, 9).unwrap();
        assert_eq!(server.unwrap_control(&good).unwrap(), inner);
    }

    #[test]
    fn tls_auth_replay_is_dropped() {
        let raw = patterned_key();
        let mut client =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Inverse, TlsAuthDigest::Sha256)
                .unwrap();
        let mut server =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Normal, TlsAuthDigest::Sha256)
                .unwrap();
        let inner = sample_control();
        let first = client.wrap_control(&inner, 9).unwrap();
        assert_eq!(server.unwrap_control(&first).unwrap(), inner);
        assert_eq!(
            server.unwrap_control(&first).unwrap_err(),
            CryptError::ReplayDetected(1)
        );
        let second = client.wrap_control(&inner, 10).unwrap();
        assert_eq!(server.unwrap_control(&second).unwrap(), inner);
    }

    #[test]
    fn tls_auth_truncated_or_garbage_key_is_rejected() {
        let garbage = TlsAuth::from_profile("AAAA", None, None).unwrap_err();
        assert!(garbage.to_string().contains("tls-auth"), "{garbage}");
        let truncated = "ab".repeat(32);
        let short = TlsAuth::from_profile(&truncated, Some(1), Some("SHA1")).unwrap_err();
        assert!(short.to_string().contains("tls-auth"), "{short}");
        let not_hex =
            "-----BEGIN OpenVPN Static key V1-----\nzzzz\n-----END OpenVPN Static key V1-----\n";
        assert!(TlsAuth::from_profile(not_hex, None, None).is_err());
        assert!(
            TlsAuth::from_static_key(
                &[0u8; 16],
                TlsAuthDirection::Bidirectional,
                TlsAuthDigest::Sha1
            )
            .is_err()
        );
    }

    #[test]
    fn tls_auth_unsupported_digest_is_rejected() {
        let raw = patterned_key();
        let mut text = String::from("-----BEGIN OpenVPN Static key V1-----\n");
        for (index, byte) in raw.iter().enumerate() {
            text.push_str(&format!("{byte:02x}"));
            if index % 16 == 15 {
                text.push('\n');
            }
        }
        text.push_str("-----END OpenVPN Static key V1-----\n");
        let error = TlsAuth::from_profile(&text, None, Some("SHA512")).unwrap_err();
        assert!(error.to_string().contains("SHA512"), "{error}");
        let loaded = TlsAuth::from_profile(&text, None, None).unwrap();
        let direct =
            TlsAuth::from_static_key(&raw, TlsAuthDirection::Bidirectional, TlsAuthDigest::Sha1)
                .unwrap();
        let inner = sample_control();
        assert_eq!(
            loaded.sign_control(&inner, 3, 5).unwrap(),
            direct.sign_control(&inner, 3, 5).unwrap()
        );
    }
}
