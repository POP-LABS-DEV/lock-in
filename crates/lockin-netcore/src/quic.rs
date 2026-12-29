//! QUIC v1 & v2 Initial. The version's public salt opens the header and the client initial secrets.

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA256, KeyType, Prk, Salt};

const QUIC_V1: u32 = 0x0000_0001;
const QUIC_V2: u32 = 0x6b33_43cf;

const INITIAL_SALT_V1: [u8; 20] = [
    0x38, 0x76, 0x2c, 0xf7, 0xf5, 0x59, 0x34, 0xb3, 0x4d, 0x17, 0x9a, 0xe6, 0xa4, 0xc8, 0x0c, 0xad,
    0xcc, 0xbb, 0x7f, 0x0a,
];

const INITIAL_SALT_V2: [u8; 20] = [
    0x0d, 0xed, 0xe3, 0xde, 0xf7, 0x00, 0xa6, 0xdb, 0x81, 0x93, 0x81, 0xbe, 0x6e, 0x26, 0x9d, 0xcb,
    0xf9, 0xbd, 0x2e, 0xd9,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuicVersion {
    V1,
    V2,
}

impl QuicVersion {
    fn from_wire(version: u32) -> Option<Self> {
        match version {
            QUIC_V1 => Some(Self::V1),
            QUIC_V2 => Some(Self::V2),
            _ => None,
        }
    }

    fn salt(self) -> &'static [u8; 20] {
        match self {
            Self::V1 => &INITIAL_SALT_V1,
            Self::V2 => &INITIAL_SALT_V2,
        }
    }

    fn key_label(self) -> &'static str {
        match self {
            Self::V1 => "quic key",
            Self::V2 => "quicv2 key",
        }
    }

    fn iv_label(self) -> &'static str {
        match self {
            Self::V1 => "quic iv",
            Self::V2 => "quicv2 iv",
        }
    }

    fn hp_label(self) -> &'static str {
        match self {
            Self::V1 => "quic hp",
            Self::V2 => "quicv2 hp",
        }
    }

    fn initial_type_bits(self) -> u8 {
        match self {
            Self::V1 => 0x00,
            Self::V2 => 0x10,
        }
    }
}

struct KeyLen(usize);

impl KeyType for KeyLen {
    fn len(&self) -> usize {
        self.0
    }
}

struct Secrets {
    key: [u8; 16],
    iv: [u8; 12],
    hp: [u8; 16],
}

pub(crate) fn initial_info(packet: &mut [u8]) -> Option<(&str, bool)> {
    let plain = decrypt_initial(packet)?;
    let sni = sni_from_frames(plain)?;
    let real_ech = crypto_from_frames(plain).is_some_and(client_hello_has_real_ech);
    Some((sni, real_ech))
}

#[cfg(test)]
pub(crate) fn initial_sni(packet: &mut [u8]) -> Option<&str> {
    sni_from_frames(decrypt_initial(packet)?)
}

fn decrypt_initial(packet: &mut [u8]) -> Option<&[u8]> {
    let header = protected_header(packet)?;
    let secrets = client_secrets(header.version, &header.dcid[..header.dcid_len])?;
    let mask = header_mask(
        &secrets.hp,
        &packet[header.pn_offset + 4..header.pn_offset + 20],
    )?;
    packet[0] ^= mask[0] & 0x0f;
    if packet[0] & 0x40 == 0 || (packet[0] & 0x30) != header.version.initial_type_bits() {
        return None;
    }
    let pn_len = usize::from((packet[0] & 0x03) + 1);
    let aad_len = header.pn_offset + pn_len;
    let end = header.pn_offset + header.payload_len;
    if pn_len > 4 || aad_len > 256 || end > packet.len() || aad_len + 16 > end {
        return None;
    }
    for index in 0..pn_len {
        packet[header.pn_offset + index] ^= mask[1 + index];
    }
    let mut pn = 0_u64;
    for index in 0..pn_len {
        pn = (pn << 8) | u64::from(packet[header.pn_offset + index]);
    }
    let mut aad = [0_u8; 256];
    aad[..aad_len].copy_from_slice(&packet[..aad_len]);
    let unbound = UnboundKey::new(&AES_128_GCM, &secrets.key).ok()?;
    let opener = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(sample_nonce(&secrets.iv, pn));
    opener
        .open_in_place(nonce, Aad::from(&aad[..aad_len]), &mut packet[aad_len..end])
        .ok()
        .map(|plain| &*plain)
}

struct Protected {
    version: QuicVersion,
    pn_offset: usize,
    payload_len: usize,
    dcid: [u8; 20],
    dcid_len: usize,
}

fn protected_header(packet: &[u8]) -> Option<Protected> {
    if packet.len() < 7 || packet[0] & 0x80 == 0 {
        return None;
    }
    let version = QuicVersion::from_wire(u32::from_be_bytes(packet.get(1..5)?.try_into().ok()?))?;
    let mut index = 5;
    let dcid_len = usize::from(*packet.get(index)?);
    if dcid_len > 20 {
        return None;
    }
    index += 1;
    let mut dcid = [0_u8; 20];
    dcid[..dcid_len].copy_from_slice(packet.get(index..index + dcid_len)?);
    index += dcid_len;
    let scid_len = usize::from(*packet.get(index)?);
    index += 1 + scid_len;
    if index > packet.len() {
        return None;
    }
    let (token_len, token_var) = read_varint(packet.get(index..)?)?;
    index = index
        .checked_add(token_var)?
        .checked_add(usize::try_from(token_len).ok()?)?;
    let (payload_len, length_var) = read_varint(packet.get(index..)?)?;
    index = index.checked_add(length_var)?;
    let payload_len = usize::try_from(payload_len).ok()?;
    if packet.len() < index.checked_add(payload_len)? || packet.len() < index.checked_add(20)? {
        return None;
    }
    Some(Protected {
        version,
        pn_offset: index,
        payload_len,
        dcid,
        dcid_len,
    })
}

fn client_secrets(version: QuicVersion, dcid: &[u8]) -> Option<Secrets> {
    let salt = Salt::new(HKDF_SHA256, version.salt());
    let initial = salt.extract(dcid);
    let mut secret = [0_u8; 32];
    expand(&initial, "client in", &mut secret)?;
    let client = Prk::new_less_safe(HKDF_SHA256, &secret);
    let mut key = [0_u8; 16];
    let mut iv = [0_u8; 12];
    let mut hp = [0_u8; 16];
    expand(&client, version.key_label(), &mut key)?;
    expand(&client, version.iv_label(), &mut iv)?;
    expand(&client, version.hp_label(), &mut hp)?;
    Some(Secrets { key, iv, hp })
}

fn expand(prk: &Prk, label: &str, out: &mut [u8]) -> Option<()> {
    let mut info = [0_u8; 80];
    let written = hkdf_info(u16::try_from(out.len()).ok()?, label, &mut info)?;
    let binding = [&info[..written]];
    let okm = prk.expand(&binding, KeyLen(out.len())).ok()?;
    okm.fill(out).ok()
}

fn hkdf_info(length: u16, label: &str, out: &mut [u8]) -> Option<usize> {
    let prefix = b"tls13 ";
    let label_len = prefix.len() + label.len();
    if label_len > 255 || out.len() < 3 + label_len + 1 {
        return None;
    }
    out[0..2].copy_from_slice(&length.to_be_bytes());
    out[2] = u8::try_from(label_len).ok()?;
    out[3..9].copy_from_slice(prefix);
    out[9..9 + label.len()].copy_from_slice(label.as_bytes());
    let next = 9 + label.len();
    out[next] = 0;
    Some(next + 1)
}

fn header_mask(hp: &[u8; 16], sample: &[u8]) -> Option<[u8; 16]> {
    if sample.len() != 16 {
        return None;
    }
    let cipher = Aes128::new_from_slice(hp).ok()?;
    let mut block = GenericArray::clone_from_slice(sample);
    cipher.encrypt_block(&mut block);
    let mut mask = [0_u8; 16];
    mask.copy_from_slice(&block);
    Some(mask)
}

fn sample_nonce(iv: &[u8; 12], pn: u64) -> [u8; 12] {
    let mut nonce = *iv;
    let encoded = pn.to_be_bytes();
    for index in 0..8 {
        nonce[4 + index] ^= encoded[index];
    }
    nonce
}

fn read_varint(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    let len = 1_usize << (first >> 6);
    if data.len() < len {
        return None;
    }
    let mut value = u64::from(first & 0x3f);
    for byte in &data[1..len] {
        value = (value << 8) | u64::from(*byte);
    }
    Some((value, len))
}

fn sni_from_frames(plain: &[u8]) -> Option<&str> {
    client_hello_sni(crypto_from_frames(plain)?)
}

fn crypto_from_frames(plain: &[u8]) -> Option<&[u8]> {
    let mut index = 0;
    while index < plain.len() {
        match plain[index] {
            0x00 | 0x01 => index += 1,
            0x06 => {
                index += 1;
                let (offset, used) = read_varint(plain.get(index..)?)?;
                if offset != 0 {
                    return None;
                }
                index += used;
                let (len, used) = read_varint(plain.get(index..)?)?;
                index += used;
                let len = usize::try_from(len).ok()?;
                let end = plain.len().min(index.saturating_add(len));
                return plain.get(index..end);
            }
            _ => return None,
        }
    }
    None
}

fn client_hello_sni(message: &[u8]) -> Option<&str> {
    if message.first() != Some(&0x01) || message.len() < 4 {
        return None;
    }
    let len =
        usize::from(message[1]) << 16 | usize::from(message[2]) << 8 | usize::from(message[3]);
    // Post-quantum (ML-KEM-768) ClientHellos frequently span two packets at MTU 1280.
    // Parse as many complete extensions as fit in the first packet so SNI is still
    // extracted when it appears ahead of large key_share extensions.
    let body_end = message.len().min(4_usize.saturating_add(len));
    let body = message.get(4..body_end)?;
    if body.len() < 35 {
        return None;
    }
    let mut index = 34;
    let session = usize::from(*body.get(index)?);
    index += 1 + session;
    let suites = usize::from(u16::from_be_bytes(
        body.get(index..index + 2)?.try_into().ok()?,
    ));
    index += 2 + suites;
    let methods = usize::from(*body.get(index)?);
    index += 1 + methods;
    let ext_len = usize::from(u16::from_be_bytes(
        body.get(index..index + 2)?.try_into().ok()?,
    ));
    index += 2;
    let ext_end = body.len().min(index.saturating_add(ext_len));
    let mut sni = None;
    while index + 4 <= ext_end {
        let kind = u16::from_be_bytes([body[index], body[index + 1]]);
        let size = usize::from(u16::from_be_bytes([body[index + 2], body[index + 3]]));
        index += 4;
        if index.saturating_add(size) > ext_end {
            break;
        }
        let data = body.get(index..index + size)?;
        if kind == 0 {
            sni = sni_extension(data);
        }
        index += size;
    }
    sni
}

fn sni_extension(data: &[u8]) -> Option<&str> {
    let list = usize::from(u16::from_be_bytes(data.get(..2)?.try_into().ok()?));
    if data.len() < 2 + list {
        return None;
    }
    let mut index = 2;
    let end = 2 + list;
    while index + 3 <= end {
        let kind = data[index];
        let size = usize::from(u16::from_be_bytes([data[index + 1], data[index + 2]]));
        index += 3;
        let name = data.get(index..index + size)?;
        if kind == 0 {
            return std::str::from_utf8(name).ok();
        }
        index += size;
    }
    None
}

/// TCP `ClientHello` inspection. `Found` is a complete hello with SNI and no ECH.
/// A short record is `NeedMoreBytes` only for handshake type `0x01`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TlsRead {
    Found(String),
    NeedMoreBytes { expected_record_len: usize },
    NoSniOrInvalid(TlsInvalid),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TlsInvalid {
    EchDetected { outer_sni: Option<String> },
    NoSniExtension,
    NotClientHello(u8),
    MalformedTls,
}

pub(crate) fn tls_sni(payload: &[u8]) -> TlsRead {
    if payload.first() != Some(&0x16) || payload.len() < 5 {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    if payload[1] != 0x03 || !matches!(payload[2], 0x01..=0x04) {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    let record_len = usize::from(u16::from_be_bytes([payload[3], payload[4]]));
    if record_len == 0 || payload.len() < 6 {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    let handshake_type = payload[5];
    if handshake_type != 0x01 {
        return TlsRead::NoSniOrInvalid(TlsInvalid::NotClientHello(handshake_type));
    }
    let record_end = 5 + record_len;
    let handshake_end = if payload.len() >= 9 {
        let body = (usize::from(payload[6]) << 16)
            | (usize::from(payload[7]) << 8)
            | usize::from(payload[8]);
        9 + body
    } else {
        record_end
    };
    if payload.len() < record_end.max(handshake_end) {
        return TlsRead::NeedMoreBytes {
            expected_record_len: record_len,
        };
    }
    parse_complete_client_hello(&payload[5..handshake_end.max(9).min(payload.len())])
}

fn parse_complete_client_hello(handshake: &[u8]) -> TlsRead {
    if handshake.first() != Some(&0x01) || handshake.len() < 4 {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    let body_len = (usize::from(handshake[1]) << 16)
        | (usize::from(handshake[2]) << 8)
        | usize::from(handshake[3]);
    let Some(body) = handshake.get(4..4 + body_len) else {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    };
    if body.len() < 35 {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    let mut index = 34;
    let Some(session) = body.get(index).copied() else {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    };
    index += 1 + usize::from(session);
    let Some(suites) = read_u16(body, index) else {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    };
    index += 2 + usize::from(suites);
    let Some(methods) = body.get(index).copied() else {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    };
    index += 1 + usize::from(methods);
    let Some(ext_len) = read_u16(body, index) else {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    };
    index += 2;
    let ext_end = index + usize::from(ext_len);
    if ext_end > body.len() {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    let mut sni = None;
    let mut ech = false;
    while index + 4 <= ext_end {
        let Some(kind) = read_u16(body, index) else {
            return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
        };
        let Some(size) = read_u16(body, index + 2) else {
            return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
        };
        index += 4;
        let size = usize::from(size);
        if index + size > ext_end {
            return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
        }
        let data = &body[index..index + size];
        if kind == 0 {
            sni = sni_owned(data);
        }
        if kind == 0xfe0d {
            ech = true;
        }
        index += size;
    }
    if index != ext_end {
        return TlsRead::NoSniOrInvalid(TlsInvalid::MalformedTls);
    }
    if ech {
        return TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected { outer_sni: sni });
    }
    match sni {
        Some(name) => TlsRead::Found(name),
        None => TlsRead::NoSniOrInvalid(TlsInvalid::NoSniExtension),
    }
}

fn read_u16(bytes: &[u8], index: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(index..index + 2)?.try_into().ok()?,
    ))
}

/// True when a TLS record carries real RFC 9460 outer ECH, not GREASE.
#[must_use]
pub(crate) fn tls_record_has_real_ech(payload: &[u8]) -> bool {
    if payload.len() < 9 || payload.first() != Some(&0x16) {
        return false;
    }
    let handshake = payload.get(5..).unwrap_or(&[]);
    client_hello_has_real_ech(handshake)
}

fn client_hello_has_real_ech(handshake: &[u8]) -> bool {
    if handshake.first() != Some(&0x01) || handshake.len() < 4 {
        return false;
    }
    let body_len = (usize::from(handshake[1]) << 16)
        | (usize::from(handshake[2]) << 8)
        | usize::from(handshake[3]);
    let Some(body) = handshake.get(4..4 + body_len.min(handshake.len().saturating_sub(4))) else {
        return false;
    };
    if body.len() < 35 {
        return false;
    }
    let mut index = 34;
    let Some(session) = body.get(index).copied() else {
        return false;
    };
    index += 1 + usize::from(session);
    let Some(suites) = read_u16(body, index) else {
        return false;
    };
    index += 2 + usize::from(suites);
    let Some(methods) = body.get(index).copied() else {
        return false;
    };
    index += 1 + usize::from(methods);
    let Some(ext_len) = read_u16(body, index) else {
        return false;
    };
    index += 2;
    let ext_end = index.saturating_add(usize::from(ext_len)).min(body.len());
    while index + 4 <= ext_end {
        let Some(kind) = read_u16(body, index) else {
            return false;
        };
        let Some(size) = read_u16(body, index + 2) else {
            return false;
        };
        index += 4;
        let size = usize::from(size);
        if index + size > ext_end {
            return false;
        }
        if kind == 0xfe0d && ech_is_real(&body[index..index + size]) {
            return true;
        }
        index += size;
    }
    false
}

/// Outer ECH starts with type `0x00`. HPKE GREASE ids are optional, so Firefox
/// GREASE with HKDF-SHA256 and AES-128-GCM or `ChaCha20` looks the same as real ECH.
fn ech_is_real(data: &[u8]) -> bool {
    if data.first() != Some(&0x00) {
        return false;
    }
    if data.len() < 5 {
        return true;
    }
    let kdf = u16::from_be_bytes([data[1], data[2]]);
    let aead = u16::from_be_bytes([data[3], data[4]]);
    let grease = |id: u16| (id & 0x0f0f) == 0x0a0a;
    !(grease(kdf) && grease(aead))
}

fn sni_owned(data: &[u8]) -> Option<String> {
    sni_extension(data).map(str::to_owned)
}

/// A QUIC v1 Initial whose client hello names `sni`. The destination connection id is fixed.
#[must_use]
pub fn client_initial(sni: &str) -> Vec<u8> {
    craft_client_initial(&[0x83, 0x94, 0xc8, 0xf0, 0x3e, 0x51, 0x57, 0x08], sni)
}

pub(crate) fn craft_client_initial(dcid: &[u8], sni: &str) -> Vec<u8> {
    craft_client_initial_version(QuicVersion::V1, dcid, sni)
}

fn craft_client_initial_version(version: QuicVersion, dcid: &[u8], sni: &str) -> Vec<u8> {
    let plain = crypto_client_hello(sni);
    let secrets = client_secrets(version, dcid).expect("client initial secrets");
    let pn_len = 2;
    let payload_len = pn_len + plain.len() + 16;
    let mut packet = Vec::new();
    let wire_version = match version {
        QuicVersion::V1 => QUIC_V1,
        QuicVersion::V2 => QUIC_V2,
    };
    packet.push(0xc0 | version.initial_type_bits() | u8::try_from(pn_len - 1).unwrap_or(0));
    packet.extend_from_slice(&wire_version.to_be_bytes());
    packet.push(u8::try_from(dcid.len()).unwrap_or(0));
    packet.extend_from_slice(dcid);
    packet.push(0);
    write_varint(&mut packet, 0);
    write_varint(&mut packet, u64::try_from(payload_len).unwrap_or(0));
    let pn_offset = packet.len();
    packet.extend_from_slice(&[0, 1]);
    let aad = packet.clone();
    let mut body = plain;
    let unbound = UnboundKey::new(&AES_128_GCM, &secrets.key).expect("quic key");
    let sealer = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(sample_nonce(&secrets.iv, 1));
    sealer
        .seal_in_place_append_tag(nonce, Aad::from(aad.as_slice()), &mut body)
        .expect("seal initial");
    packet.extend_from_slice(&body);
    let mask = header_mask(&secrets.hp, &packet[pn_offset + 4..pn_offset + 20]).expect("header");
    packet[0] ^= mask[0] & 0x0f;
    for index in 0..pn_len {
        packet[pn_offset + index] ^= mask[1 + index];
    }
    packet
}

fn crypto_client_hello(sni: &str) -> Vec<u8> {
    let name = sni.as_bytes();
    let sni_body = 5 + name.len();
    let ext_total = 4 + sni_body;
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x22; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext_total).unwrap_or(0).to_be_bytes());
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body).unwrap_or(0).to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body - 2).unwrap_or(0).to_be_bytes());
    body.push(0);
    body.extend_from_slice(&u16::try_from(name.len()).unwrap_or(0).to_be_bytes());
    body.extend_from_slice(name);
    let mut handshake = Vec::new();
    handshake.push(0x01);
    let len = u32::try_from(body.len()).unwrap_or(0).to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut frame = vec![0x06, 0x00];
    write_varint(&mut frame, u64::try_from(handshake.len()).unwrap_or(0));
    frame.extend_from_slice(&handshake);
    frame
}

fn write_varint(out: &mut Vec<u8>, value: u64) {
    if value < 64 {
        out.push(u8::try_from(value).unwrap_or(0));
    } else {
        let encoded = u16::try_from(value).unwrap_or(0) | 0x4000;
        out.extend_from_slice(&encoded.to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quic_v1_initial_round_trips_sni() {
        let packet = client_initial("blocked.example");
        let mut owned = packet.clone();
        let sni = initial_sni(&mut owned).unwrap();
        assert_eq!(sni, "blocked.example");
    }

    #[test]
    fn quic_v2_initial_round_trips_sni() {
        let packet = craft_client_initial_version(
            QuicVersion::V2,
            &[0x83, 0x94, 0xc8, 0xf0, 0x3e, 0x51, 0x57, 0x08],
            "rr1.googlevideo.com",
        );
        let mut owned = packet;
        let sni = initial_sni(&mut owned).unwrap();
        assert_eq!(sni, "rr1.googlevideo.com");
    }

    #[test]
    fn fragmented_post_quantum_client_hello_still_extracts_sni() {
        let name = b"www.youtube.com";
        let sni_body = 5 + name.len();
        // Append a huge trailing key_share extension (1220 bytes) and truncate mid-extension
        // to simulate an ML-KEM-768 ClientHello split across two 1280-byte packets.
        let key_share_len = 1220_usize;
        let ext_total = (4 + sni_body) + (4 + key_share_len);
        let mut body = Vec::new();
        body.extend_from_slice(&0x0303_u16.to_be_bytes());
        body.extend_from_slice(&[0x22; 32]);
        body.push(0);
        body.extend_from_slice(&2_u16.to_be_bytes());
        body.extend_from_slice(&0x1301_u16.to_be_bytes());
        body.push(1);
        body.push(0);
        body.extend_from_slice(&u16::try_from(ext_total).unwrap().to_be_bytes());
        body.extend_from_slice(&0_u16.to_be_bytes());
        body.extend_from_slice(&u16::try_from(sni_body).unwrap().to_be_bytes());
        body.extend_from_slice(&u16::try_from(sni_body - 2).unwrap().to_be_bytes());
        body.push(0);
        body.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
        body.extend_from_slice(name);
        // Trailing truncated key_share (type 0x0033)
        body.extend_from_slice(&0x0033_u16.to_be_bytes());
        body.extend_from_slice(&u16::try_from(key_share_len).unwrap().to_be_bytes());
        body.extend_from_slice(&[0xaa; 200]); // truncated: only 200 of 1220 bytes present
        let full_body_len = body.len() + (key_share_len - 200);
        let mut handshake = vec![0x01];
        let len_bytes = u32::try_from(full_body_len).unwrap().to_be_bytes();
        handshake.extend_from_slice(&len_bytes[1..]);
        handshake.extend_from_slice(&body);
        assert_eq!(client_hello_sni(&handshake), Some("www.youtube.com"));
    }
}
