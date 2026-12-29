//! ChaCha20-Poly1305 for one sealed file, and the verifier header.
//!
//! The file nonce is 12 bytes. The first 8 are random and the last 4 are a chunk
//! counter, so a large file does not reuse a nonce and does not sit in one buffer.
//! The verifier is a single ciphertext. A wrong passphrase fails there.

use std::io::{Read, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use zeroize::Zeroizing;

const VERIFIER_MAGIC: &[u8] = b"LIEV1";
const FILE_MAGIC: &[u8] = b"LIF1";
const VERIFIER_PLAIN: &[u8] = b"lockin-eval-ok";
const M_KIB: u32 = 19_456;
const T_COST: u32 = 2;
const P_COST: u32 = 1;
const CHUNK: usize = 1024 * 1024;
const CHUNK_MAX: u32 = 1024 * 1024 + 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Image,
    Video,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sniffed {
    pub mime: String,
    pub kind: MediaKind,
}

pub(crate) fn derive_key(passphrase: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    if passphrase.is_empty() {
        return Err("empty passphrase".to_owned());
    }
    if salt.len() != 16 {
        return Err("salt length".to_owned());
    }
    let params = Params::new(M_KIB, T_COST, P_COST, Some(32)).map_err(|err| err.to_string())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0_u8; 32]);
    argon
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut())
        .map_err(|err| err.to_string())?;
    Ok(key)
}

pub(crate) fn new_verifier(passphrase: &str) -> Result<Vec<u8>, String> {
    let mut salt = [0_u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let key = derive_key(passphrase, &salt)?;
    let mut nonce_bytes = [0_u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()));
    let sealed = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), VERIFIER_PLAIN)
        .map_err(|_| "verifier seal".to_owned())?;
    let mut out = Vec::with_capacity(5 + 16 + 12 + 4 + sealed.len());
    out.extend_from_slice(VERIFIER_MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&M_KIB.to_le_bytes());
    out.extend_from_slice(&T_COST.to_le_bytes());
    out.extend_from_slice(&P_COST.to_le_bytes());
    out.extend_from_slice(&nonce_bytes);
    let len = u32::try_from(sealed.len()).map_err(|_| "verifier length".to_owned())?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Fails before any media ciphertext is touched.
pub(crate) fn open_verifier(passphrase: &str, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, String> {
    let rest = bytes
        .strip_prefix(VERIFIER_MAGIC)
        .ok_or_else(|| "verifier magic".to_owned())?;
    if rest.len() < 16 + 12 + 12 + 4 {
        return Err("verifier truncated".to_owned());
    }
    let (salt, rest) = rest.split_at(16);
    let (costs, rest) = rest.split_at(12);
    let m = u32::from_le_bytes(costs[0..4].try_into().unwrap_or([0; 4]));
    let t = u32::from_le_bytes(costs[4..8].try_into().unwrap_or([0; 4]));
    let p = u32::from_le_bytes(costs[8..12].try_into().unwrap_or([0; 4]));
    if m != M_KIB || t != T_COST || p != P_COST {
        return Err("verifier params".to_owned());
    }
    let (nonce, rest) = rest.split_at(12);
    if rest.len() < 4 {
        return Err("verifier truncated".to_owned());
    }
    let len = u32::from_le_bytes(rest[..4].try_into().unwrap_or([0; 4]));
    let sealed = rest.get(4..4 + len as usize).ok_or("verifier truncated")?;
    let key = derive_key(passphrase, salt)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key.as_ref()));
    let opened = cipher
        .decrypt(Nonce::from_slice(nonce), sealed)
        .map_err(|_| "wrong passphrase".to_owned())?;
    if opened != VERIFIER_PLAIN {
        return Err("verifier plaintext".to_owned());
    }
    Ok(key)
}

pub(crate) fn sniff(header: &[u8]) -> Option<Sniffed> {
    if header.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(image("image/jpeg"));
    }
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(image("image/png"));
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Some(image("image/gif"));
    }
    if header.len() >= 12 && header.starts_with(b"RIFF") && &header[8..12] == b"WEBP" {
        return Some(image("image/webp"));
    }
    if is_mp4(header) {
        return Some(video("video/mp4"));
    }
    if header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Some(video("video/webm"));
    }
    None
}

fn image(mime: &str) -> Sniffed {
    Sniffed {
        mime: mime.to_owned(),
        kind: MediaKind::Image,
    }
}

fn video(mime: &str) -> Sniffed {
    Sniffed {
        mime: mime.to_owned(),
        kind: MediaKind::Video,
    }
}

fn is_mp4(header: &[u8]) -> bool {
    if header.len() < 12 || &header[4..8] != b"ftyp" {
        return false;
    }
    let brand = &header[8..12];
    matches!(
        brand,
        b"mp41" | b"mp42" | b"isom" | b"iso2" | b"avc1" | b"iso5" | b"iso6" | b"mp4v" | b"M4V "
    )
}

pub(crate) fn extension_for(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        _ => "bin",
    }
}

/// Encrypt `plain` to `out`. One random nonce prefix per call.
pub(crate) fn seal_stream<R: Read, W: Write>(
    key: &[u8; 32],
    mut plain: R,
    mut out: W,
) -> Result<(), String> {
    let mut prefix = [0_u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut prefix);
    out.write_all(FILE_MAGIC).map_err(|err| err.to_string())?;
    out.write_all(&prefix).map_err(|err| err.to_string())?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let mut buffer = vec![0_u8; CHUNK];
    let mut counter: u32 = 0;
    loop {
        let read = read_full(&mut plain, &mut buffer)?;
        if read == 0 {
            break;
        }
        let nonce = chunk_nonce(prefix, counter);
        counter = counter.checked_add(1).ok_or("too many chunks")?;
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce), &buffer[..read])
            .map_err(|_| "seal chunk".to_owned())?;
        let len = u32::try_from(sealed.len()).map_err(|_| "chunk length".to_owned())?;
        out.write_all(&len.to_le_bytes())
            .map_err(|err| err.to_string())?;
        out.write_all(&sealed).map_err(|err| err.to_string())?;
    }
    out.write_all(&0_u32.to_le_bytes())
        .map_err(|err| err.to_string())?;
    Ok(())
}

pub(crate) fn open_stream<R: Read, W: Write>(
    key: &[u8; 32],
    mut sealed: R,
    mut out: W,
) -> Result<(), String> {
    let mut magic = [0_u8; 4];
    read_exact(&mut sealed, &mut magic)?;
    if magic.as_slice() != FILE_MAGIC {
        return Err("file magic".to_owned());
    }
    let mut prefix = [0_u8; 8];
    read_exact(&mut sealed, &mut prefix)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let mut counter: u32 = 0;
    loop {
        let mut len_buf = [0_u8; 4];
        read_exact(&mut sealed, &mut len_buf)?;
        let len = u32::from_le_bytes(len_buf);
        if len == 0 {
            return Ok(());
        }
        if len > CHUNK_MAX {
            return Err("chunk too large".to_owned());
        }
        let body_len = usize::try_from(len).map_err(|_| "chunk length".to_owned())?;
        let mut body = vec![0_u8; body_len];
        read_exact(&mut sealed, &mut body)?;
        let nonce = chunk_nonce(prefix, counter);
        counter = counter.checked_add(1).ok_or("too many chunks")?;
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce), body.as_slice())
            .map_err(|_| "open chunk".to_owned())?;
        out.write_all(&plain).map_err(|err| err.to_string())?;
    }
}

fn chunk_nonce(prefix: [u8; 8], counter: u32) -> [u8; 12] {
    let mut nonce = [0_u8; 12];
    nonce[..8].copy_from_slice(&prefix);
    nonce[8..].copy_from_slice(&counter.to_le_bytes());
    nonce
}

fn read_full<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, String> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(filled)
}

fn read_exact<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<(), String> {
    let n = read_full(reader, buffer)?;
    if n != buffer.len() {
        return Err("truncated ciphertext".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{derive_key, new_verifier, open_stream, open_verifier, seal_stream, sniff};

    #[test]
    fn wrong_passphrase_fails_before_media() {
        let header = new_verifier("correct horse").unwrap();
        assert!(open_verifier("other horse", &header).is_err());
        let key = open_verifier("correct horse", &header).unwrap();
        assert_eq!(key.len(), 32);
    }

    #[test]
    fn a_file_round_trips_with_its_own_nonce() {
        let salt = [7_u8; 16];
        let key = derive_key("phrase", &salt).unwrap();
        let plain = vec![9_u8; 3_000_000];
        let mut sealed = Vec::new();
        seal_stream(&key, plain.as_slice(), &mut sealed).unwrap();
        let mut opened = Vec::new();
        open_stream(&key, sealed.as_slice(), &mut opened).unwrap();
        assert_eq!(opened, plain);
        let mut other = key;
        other[0] ^= 1;
        let mut rejected = Vec::new();
        assert!(open_stream(&other, sealed.as_slice(), &mut rejected).is_err());
    }

    #[test]
    fn known_magic_is_typed_and_heic_is_not_guessed() {
        assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0x00]).unwrap().mime, "image/jpeg");
        assert_eq!(sniff(b"GIF89a....").unwrap().mime, "image/gif");
        let mut webp = b"RIFF....WEBP".to_vec();
        webp[4..8].copy_from_slice(&20_u32.to_le_bytes());
        assert_eq!(sniff(&webp).unwrap().mime, "image/webp");
        let mut mp4 = vec![0_u8; 12];
        mp4[4..8].copy_from_slice(b"ftyp");
        mp4[8..12].copy_from_slice(b"mp42");
        assert_eq!(sniff(&mp4).unwrap().mime, "video/mp4");
        mp4[8..12].copy_from_slice(b"M4V ");
        assert_eq!(sniff(&mp4).unwrap().mime, "video/mp4");
        mp4[8..12].copy_from_slice(b"heic");
        assert!(sniff(&mp4).is_none());
        assert!(sniff(b"not media").is_none());
    }
}
