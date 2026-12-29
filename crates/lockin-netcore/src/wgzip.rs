//! Reads a zip archive of wg-quick configs.
//!
//! A provider ships several `.conf` files in one archive. Every `.conf` goes
//! through [`parse_wg_quick`], so the `PreUp`/`PostUp` refusal still runs. The
//! archive is bounded before anything is inflated: 256 KiB on the wire and 20
//! entries. Inflated output is bounded too, so a bomb cannot expand.
//!
//! shortcut: the zip reader is hand-rolled because `lockin-netcore` takes no
//! new dependency for this. It covers stored and deflated entries only;
//! upgrade to the `zip` crate for zip64, bzip2, lzma, or encrypted archives.

use std::cmp::Ordering;

use thiserror::Error;

use crate::error::Error;
use crate::wgquick::{WgConfigError, parse_wg_quick};

/// Largest zip archive accepted, in bytes.
pub const MAX_ZIP_BYTES: usize = 256 * 1024;

/// Most entries a zip archive may hold.
pub const MAX_ZIP_ENTRIES: usize = 20;

/// Most bytes one entry may inflate to. A wg-quick config is under a kilobyte.
pub const MAX_ENTRY_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WgZipError {
    #[error("zip is larger than 262144 bytes")]
    TooLarge,
    #[error("zip holds more than 20 entries")]
    TooManyEntries,
    #[error("not a zip archive")]
    NotZip,
    #[error("zip has no .conf entry")]
    NoConfigs,
    #[error("zip entry {0} is not utf-8")]
    NotUtf8(String),
    #[error("zip entry {0} uses unsupported compression {1}")]
    Unsupported(String, usize),
    #[error("zip entry {0} inflates past 65536 bytes")]
    InflatedTooLarge(String),
    #[error("zip entry {0} is corrupt")]
    Corrupt(String),
    #[error("{0}")]
    Config(WgConfigError),
}

impl From<WgZipError> for Error {
    fn from(_: WgZipError) -> Self {
        Error::BadConfig
    }
}

/// Reads every `.conf` entry in a zip archive and returns its name and text.
///
/// Non-`.conf` entries are ignored. Each `.conf` is parsed, so a forbidden
/// directive refuses the whole archive.
///
/// # Errors
///
/// [`WgZipError::TooLarge`] past 256 KiB, [`WgZipError::TooManyEntries`] past 20
/// entries, [`WgZipError::NoConfigs`] when no entry ends in `.conf`, and
/// [`WgZipError::Config`] when one `.conf` is not wg-quick.
pub fn parse_wg_zip(bytes: &[u8]) -> Result<Vec<(String, String)>, WgZipError> {
    if bytes.len() > MAX_ZIP_BYTES {
        return Err(WgZipError::TooLarge);
    }
    let entries = central_directory(bytes)?;
    let mut configs = Vec::new();
    for entry in &entries {
        if !entry.name.to_ascii_lowercase().ends_with(".conf") {
            continue;
        }
        let text = entry.read(bytes)?;
        // parse_wg_quick validates; the text is what the caller imports.
        parse_wg_quick(&text).map_err(WgZipError::Config)?;
        configs.push((entry.name.clone(), text));
    }
    if configs.is_empty() {
        return Err(WgZipError::NoConfigs);
    }
    Ok(configs)
}

/// Reads zip members whose names end with `suffix`.
///
/// Same bounds as [`parse_wg_zip`]. An empty list means no member matched.
/// Callers validate the text.
///
/// # Errors
///
/// [`WgZipError::TooLarge`], [`WgZipError::NotZip`], [`WgZipError::TooManyEntries`],
/// and the per-entry inflate errors from [`parse_wg_zip`].
pub fn read_zip_texts(bytes: &[u8], suffix: &str) -> Result<Vec<(String, String)>, WgZipError> {
    if bytes.len() > MAX_ZIP_BYTES {
        return Err(WgZipError::TooLarge);
    }
    let suffix = suffix.to_ascii_lowercase();
    let entries = central_directory(bytes)?;
    let mut texts = Vec::new();
    for entry in &entries {
        if !entry.name.to_ascii_lowercase().ends_with(&suffix) {
            continue;
        }
        texts.push((entry.name.clone(), entry.read(bytes)?));
    }
    Ok(texts)
}

/// One central directory record. Sizes come from here, never from the local
/// header, so a data descriptor does not hide them.
struct Entry {
    name: String,
    method: usize,
    compressed_size: usize,
    local_offset: usize,
}

impl Entry {
    fn read(&self, bytes: &[u8]) -> Result<String, WgZipError> {
        let at = self.local_offset;
        if !bytes
            .get(at..)
            .is_some_and(|rest| rest.starts_with(b"PK\x03\x04"))
        {
            return Err(WgZipError::NotZip);
        }
        let name_len = le16(bytes, at + 26).ok_or(WgZipError::NotZip)?;
        let extra_len = le16(bytes, at + 28).ok_or(WgZipError::NotZip)?;
        let start = at + 30 + name_len + extra_len;
        let end = start
            .checked_add(self.compressed_size)
            .ok_or(WgZipError::NotZip)?;
        let raw = bytes.get(start..end).ok_or(WgZipError::NotZip)?;
        match self.method {
            0 => {
                if raw.len() > MAX_ENTRY_BYTES {
                    return Err(WgZipError::InflatedTooLarge(self.name.clone()));
                }
                String::from_utf8(raw.to_vec()).map_err(|_| WgZipError::NotUtf8(self.name.clone()))
            }
            8 => inflate(raw, &self.name),
            other => Err(WgZipError::Unsupported(self.name.clone(), other)),
        }
    }
}

fn central_directory(bytes: &[u8]) -> Result<Vec<Entry>, WgZipError> {
    let end = end_record(bytes)?;
    let total = le16(bytes, end + 10).ok_or(WgZipError::NotZip)?;
    if total > MAX_ZIP_ENTRIES {
        return Err(WgZipError::TooManyEntries);
    }
    let mut at = le32(bytes, end + 16).ok_or(WgZipError::NotZip)?;
    let mut entries = Vec::with_capacity(total);
    for _ in 0..total {
        if !bytes
            .get(at..)
            .is_some_and(|rest| rest.starts_with(b"PK\x01\x02"))
        {
            return Err(WgZipError::NotZip);
        }
        let method = le16(bytes, at + 10).ok_or(WgZipError::NotZip)?;
        let compressed_size = le32(bytes, at + 20).ok_or(WgZipError::NotZip)?;
        let name_len = le16(bytes, at + 28).ok_or(WgZipError::NotZip)?;
        let extra_len = le16(bytes, at + 30).ok_or(WgZipError::NotZip)?;
        let comment_len = le16(bytes, at + 32).ok_or(WgZipError::NotZip)?;
        let local_offset = le32(bytes, at + 42).ok_or(WgZipError::NotZip)?;
        let name_at = at + 46;
        let name = bytes
            .get(name_at..name_at + name_len)
            .ok_or(WgZipError::NotZip)?;
        entries.push(Entry {
            name: String::from_utf8_lossy(name).into_owned(),
            method,
            compressed_size,
            local_offset,
        });
        at = name_at + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// Offset of the end of central directory record. A comment may follow it, so
/// the last match in the buffer wins.
fn end_record(bytes: &[u8]) -> Result<usize, WgZipError> {
    if bytes.len() < 22 {
        return Err(WgZipError::NotZip);
    }
    let last = bytes.len() - 22;
    (0..=last)
        .rev()
        .find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))
        .ok_or(WgZipError::NotZip)
}

fn le16(bytes: &[u8], at: usize) -> Option<usize> {
    let raw = u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?);
    Some(usize::from(raw))
}

fn le32(bytes: &[u8], at: usize) -> Option<usize> {
    let raw = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
    usize::try_from(raw).ok()
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn inflate(raw: &[u8], name: &str) -> Result<String, WgZipError> {
    let mut state = Inflater::new(name, raw);
    loop {
        let last = state.small(1)?;
        match state.small(2)? {
            0 => state.stored()?,
            1 => {
                let literals = state.tree(&fixed_literal_lengths())?;
                let distances = state.tree(&fixed_distance_lengths())?;
                state.codes(&literals, &distances)?;
            }
            2 => {
                let (literals, distances) = state.dynamic()?;
                state.codes(&literals, &distances)?;
            }
            _ => return Err(state.corrupt()),
        }
        if last == 1 {
            break;
        }
    }
    String::from_utf8(state.out).map_err(|_| WgZipError::NotUtf8(name.to_owned()))
}

fn fixed_literal_lengths() -> [u8; 288] {
    let mut lengths = [0_u8; 288];
    for (code, slot) in lengths.iter_mut().enumerate() {
        *slot = match code {
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    lengths
}

fn fixed_distance_lengths() -> [u8; 30] {
    [5_u8; 30]
}

/// One canonical Huffman table.
struct Tree {
    count: [u16; 16],
    symbol: Vec<u16>,
}

/// DEFLATE bit reader and LZ77 window. Output stops at [`MAX_ENTRY_BYTES`].
struct Inflater<'a> {
    name: &'a str,
    data: &'a [u8],
    pos: usize,
    bit: u32,
    held: usize,
    out: Vec<u8>,
}

impl<'a> Inflater<'a> {
    fn new(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            pos: 0,
            bit: 0,
            held: 0,
            out: Vec::new(),
        }
    }

    fn corrupt(&self) -> WgZipError {
        WgZipError::Corrupt(self.name.to_owned())
    }

    fn bits(&mut self, count: usize) -> Result<u32, WgZipError> {
        while self.held < count {
            let byte = *self.data.get(self.pos).ok_or_else(|| self.corrupt())?;
            self.pos += 1;
            self.bit |= u32::from(byte) << self.held;
            self.held += 8;
        }
        let value = self.bit & ((1_u32 << count) - 1);
        self.bit >>= count;
        self.held -= count;
        Ok(value)
    }

    fn small(&mut self, count: usize) -> Result<usize, WgZipError> {
        usize::try_from(self.bits(count)?).map_err(|_| self.corrupt())
    }

    fn align(&mut self) {
        let skip = self.held % 8;
        self.bit >>= skip;
        self.held -= skip;
    }

    fn push(&mut self, byte: u8) -> Result<(), WgZipError> {
        if self.out.len() >= MAX_ENTRY_BYTES {
            return Err(WgZipError::InflatedTooLarge(self.name.to_owned()));
        }
        self.out.push(byte);
        Ok(())
    }

    fn stored(&mut self) -> Result<(), WgZipError> {
        self.align();
        let len = self.small(16)?;
        let nlen = self.small(16)?;
        if len != (!nlen & 0xffff) {
            return Err(self.corrupt());
        }
        // The buffered bytes are the tail of the stream this block starts on.
        // Put them back and read the block as plain bytes.
        let buffered = self.held / 8;
        self.pos = self
            .pos
            .checked_sub(buffered)
            .ok_or_else(|| self.corrupt())?;
        self.bit = 0;
        self.held = 0;
        let end = self.pos.checked_add(len).ok_or_else(|| self.corrupt())?;
        let raw = self.data.get(self.pos..end).ok_or_else(|| self.corrupt())?;
        if self.out.len() + raw.len() > MAX_ENTRY_BYTES {
            return Err(WgZipError::InflatedTooLarge(self.name.to_owned()));
        }
        self.out.extend_from_slice(raw);
        self.pos = end;
        Ok(())
    }

    fn tree(&self, lengths: &[u8]) -> Result<Tree, WgZipError> {
        let mut count = [0_u16; 16];
        for &len in lengths {
            let len = usize::from(len);
            if len >= count.len() {
                return Err(self.corrupt());
            }
            count[len] += 1;
        }
        count[0] = 0;
        let mut offset = [0_u16; 16];
        let mut total = 0_u16;
        for len in 1..count.len() {
            offset[len] = total;
            total += count[len];
        }
        let mut symbol = vec![0_u16; lengths.len()];
        for (code, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let at = usize::from(offset[usize::from(len)]);
            let slot = symbol.get_mut(at).ok_or_else(|| self.corrupt())?;
            *slot = u16::try_from(code).map_err(|_| self.corrupt())?;
            offset[usize::from(len)] += 1;
        }
        Ok(Tree { count, symbol })
    }

    fn decode(&mut self, tree: &Tree) -> Result<u16, WgZipError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code = (code << 1) | i32::from(self.bits(1)? == 1);
            let count = i32::from(tree.count[len]);
            if code - count < first {
                let at = usize::try_from(index + (code - first)).map_err(|_| self.corrupt())?;
                return tree.symbol.get(at).copied().ok_or_else(|| self.corrupt());
            }
            index += count;
            first = (first + count) << 1;
        }
        Err(self.corrupt())
    }

    fn codes(&mut self, literals: &Tree, distances: &Tree) -> Result<(), WgZipError> {
        loop {
            let symbol = self.decode(literals)?;
            match symbol.cmp(&256) {
                Ordering::Less => {
                    self.push(u8::try_from(symbol).map_err(|_| self.corrupt())?)?;
                }
                Ordering::Equal => return Ok(()),
                Ordering::Greater => {
                    let index = usize::from(symbol - 257);
                    let extra = LENGTH_EXTRA
                        .get(index)
                        .copied()
                        .ok_or_else(|| self.corrupt())?;
                    let base = LENGTH_BASE
                        .get(index)
                        .copied()
                        .ok_or_else(|| self.corrupt())?;
                    let length = usize::from(base) + self.small(usize::from(extra))?;
                    let symbol = self.decode(distances)?;
                    let index = usize::from(symbol);
                    let extra = DISTANCE_EXTRA
                        .get(index)
                        .copied()
                        .ok_or_else(|| self.corrupt())?;
                    let base = DISTANCE_BASE
                        .get(index)
                        .copied()
                        .ok_or_else(|| self.corrupt())?;
                    let distance = usize::from(base) + self.small(usize::from(extra))?;
                    if distance > self.out.len() {
                        return Err(self.corrupt());
                    }
                    let start = self.out.len() - distance;
                    for step in 0..length {
                        let byte = *self.out.get(start + step).ok_or_else(|| self.corrupt())?;
                        self.push(byte)?;
                    }
                }
            }
        }
    }

    fn dynamic(&mut self) -> Result<(Tree, Tree), WgZipError> {
        let hlit = self.small(5)? + 257;
        let hdist = self.small(5)? + 1;
        let hclen = self.small(4)? + 4;
        let mut code_lengths = [0_u8; 19];
        for &place in CODE_ORDER.iter().take(hclen) {
            code_lengths[place] = u8::try_from(self.small(3)?).map_err(|_| self.corrupt())?;
        }
        let code_tree = self.tree(&code_lengths)?;
        let mut lengths: Vec<u8> = Vec::with_capacity(hlit + hdist);
        while lengths.len() < hlit + hdist {
            let symbol = self.decode(&code_tree)?;
            match symbol {
                0..=15 => lengths.push(u8::try_from(symbol).map_err(|_| self.corrupt())?),
                16 => {
                    let previous = *lengths.last().ok_or_else(|| self.corrupt())?;
                    let grown = lengths.len() + self.small(2)? + 3;
                    lengths.resize(grown, previous);
                }
                17 => {
                    let grown = lengths.len() + self.small(3)? + 3;
                    lengths.resize(grown, 0);
                }
                18 => {
                    let grown = lengths.len() + self.small(7)? + 11;
                    lengths.resize(grown, 0);
                }
                _ => return Err(self.corrupt()),
            }
        }
        lengths.truncate(hlit + hdist);
        let literals = self.tree(lengths.get(..hlit).ok_or_else(|| self.corrupt())?)?;
        let distances = self.tree(lengths.get(hlit..).ok_or_else(|| self.corrupt())?)?;
        Ok((literals, distances))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    /// Two deflated `.conf` entries.
    const TWO: &str = "UEsDBBQAAAAIANSFal2BRVdqkgAAAPYAAAAJAAAAd2ctYS5jb25mjY5BCsIwEEX3c4qeoJ0kFIrQRREXoQhZ6Kq4iM0ogZCWJFa8vQl6gP7hbwYe70/SJwoPPdMNVLCbTjTSp+qrYX96GIwJFGPGGNbleCM4nC/X8uEdAkyKKGTF6+7s/Dc85XFnezh5sy7Wp8xxFNnAmKgZHlrWcYTBueVNRqoy4bcAGwRFIdqYyKeRaNXOblT4Fr5QSwMEFAAAAAgA1IVqXa7JHWx8AAAA0gAAAAkAAAB3Zy1iLmNvbmaL9swrSS1KS0xOjeUKKMosSyxJ9U6tVLBVcHIMdCUS23I5pqQUpRYXA7UZGugZ6BnqGekbG3FxRQekphYBzS1NyslMhhobGOpGJLblcs1LKcjPzCsBmWtpoWdqqGdoYKBnYmVqaGFkwOWYk5NfnpriGQCyF2QtEOobcAEAUEsBAhQDFAAAAAgA1IVqXYFFV2qSAAAA9gAAAAkAAAAAAAAAAAAAAIABAAAAAHdnLWEuY29uZlBLAQIUAxQAAAAIANSFal2uyR1sfAAAANIAAAAJAAAAAAAAAAAAAACAAbkAAAB3Zy1iLmNvbmZQSwUGAAAAAAIAAgBuAAAAXAEAAAAA";

    /// One `.conf` carrying a `PostUp` line.
    const POSTUP: &str = "UEsDBBQAAAAIANSFal1yepVmmwAAAPkAAAAJAAAAd2ctYS5jb25mjY5BCsIwFET3/xS5QNskRRChi9BWKC4MRXFRXLTNVyKhKUlUvL0peoDOMJuB4U3XTAHdrR/xCtLpVx/wgB9SELFeBQilHHofZ4ymi3mWc5DWh/McSz2HfjDoSSLI/theRFuR5EFEWdbyBNBJRBfxz8Ho8U+/N+XKFFBParZ6CnHHaR7pjOUpo7sN23IKwhj7RtXI5d7vHc0ofAFQSwECFAMUAAAACADUhWpdcnqVZpsAAAD5AAAACQAAAAAAAAAAAAAAgAEAAAAAd2ctYS5jb25mUEsFBgAAAAABAAEANwAAAMIAAAAAAA==";

    /// One `.conf` carrying a `PreUp` line.
    const PREUP: &str = "UEsDBBQAAAAIANSFal3pNB1PhAAAAOIAAAAJAAAAd2ctYS5jb25mi/bMK0ktSktMTo3lCijKLEssSfVOrVSwVXAkHthyOaakFKUWFwO1GRrogaCRvrER0LzU0AKgWGpyRr5CRiYXV3RAamoR0J7SpJzMZKg16Z7ORGJbLte8lIL8zLwSoD4jA2OgNYaGxnqGBlamhhZGBlyOOTn55akpngEgd0CcYaBvwAUAUEsBAhQDFAAAAAgA1IVqXek0HU+EAAAA4gAAAAkAAAAAAAAAAAAAAIABAAAAAHdnLWEuY29uZlBLBQYAAAAAAQABADcAAACrAAAAAAA=";

    /// Two stored `.conf` entries.
    const STORED: &str = "UEsDBBQAAAAAANSFal2BRVdq9gAAAPYAAAAJAAAAd2ctYS5jb25mW0ludGVyZmFjZV0KUHJpdmF0ZUtleSA9IEFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE9CkFkZHJlc3MgPSAxMC4wLjAuMi8zMgpNVFUgPSAxMjgwCgpbUGVlcl0KUHVibGljS2V5ID0gQWdJQ0FnSUNBZ0lDQWdJQ0FnSUNBZ0lDQWdJQ0FnSUNBZ0lDQWdJQ0FnST0KRW5kcG9pbnQgPSAyMDMuMC4xMTMuMTA6NTE4MjAKQWxsb3dlZElQcyA9IDAuMC4wLjAvMApQZXJzaXN0ZW50S2VlcGFsaXZlID0gMjUKUEsDBBQAAAAAANSFal2uyR1s0gAAANIAAAAJAAAAd2ctYi5jb25mW0ludGVyZmFjZV0KUHJpdmF0ZUtleSA9IEJBUUVCQVFFQkFRRUJBUUVCQVFFQkFRRUJBUUVCQVFFQkFRRUJBUUVCQVE9CkFkZHJlc3MgPSAxMC4wLjEuMi8zMgoKW1BlZXJdClB1YmxpY0tleSA9IEJRVUZCUVVGQlFVRkJRVUZCUVVGQlFVRkJRVUZCUVVGQlFVRkJRVUZCUVU9CkVuZHBvaW50ID0gMTk4LjUxLjEwMC40OjUxODIwCkFsbG93ZWRJUHMgPSAwLjAuMC4wLzAKUEsBAhQDFAAAAAAA1IVqXYFFV2r2AAAA9gAAAAkAAAAAAAAAAAAAAIABAAAAAHdnLWEuY29uZlBLAQIUAxQAAAAAANSFal2uyR1s0gAAANIAAAAJAAAAAAAAAAAAAACAAR0BAAB3Zy1iLmNvbmZQSwUGAAAAAAIAAgBuAAAAFgIAAAAA";

    /// A `readme.txt` next to one `.conf`.
    const IGNORED: &str = "UEsDBBQAAAAIANSFal2GphA2BwAAAAUAAAAKAAAAcmVhZG1lLnR4dMtIzcnJBwBQSwMEFAAAAAgA1IVqXYFFV2qSAAAA9gAAAAkAAAB3Zy1hLmNvbmaNjkEKwjAQRfdzip6gnSQUitBFERehCFnoqriIzSiBkJYkVry9CXqA/uFvBh7vT9InCg890w1UsJtONNKn6qthf3oYjAkUY8YY1uV4IzicL9fy4R0CTIooZMXr7uz8NzzlcWd7OHmzLtanzHEU2cCYqBkeWtZxhMG55U1GqjLhtwAbBEUh2pjIp5Fo1c5uVPgWvlBLAQIUAxQAAAAIANSFal2GphA2BwAAAAUAAAAKAAAAAAAAAAAAAACAAQAAAAByZWFkbWUudHh0UEsBAhQDFAAAAAgA1IVqXYFFV2qSAAAA9gAAAAkAAAAAAAAAAAAAAIABLwAAAHdnLWEuY29uZlBLBQYAAAAAAgACAG8AAADoAAAAAAA=";

    /// A `readme.txt` and nothing else.
    const NOTES: &str = "UEsDBBQAAAAIANSFal2GphA2BwAAAAUAAAAKAAAAcmVhZG1lLnR4dMtIzcnJBwBQSwECFAMUAAAACADUhWpdhqYQNgcAAAAFAAAACgAAAAAAAAAAAAAAgAEAAAAAcmVhZG1lLnR4dFBLBQYAAAAAAQABADgAAAAvAAAAAAA=";

    /// One `.conf` that inflates to 200 KiB from 332 bytes.
    const BOMB: &str = "UEsDBBQAAAAIANSFal3ugdl42AAAAAAgAwAJAAAAd2ctYS5jb25m7cEBDQAAAMKgbO9fyh4OKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAJ4MUEsBAhQDFAAAAAgA1IVqXe6B2XjYAAAAACADAAkAAAAAAAAAAAAAAIABAAAAAHdnLWEuY29uZlBLBQYAAAAAAQABADcAAAD/AAAAAAA=";

    /// Twenty-one entries.
    const MANY: &str = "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";

    fn zip(encoded: &str) -> Vec<u8> {
        STANDARD.decode(encoded).expect("zip decodes")
    }

    #[test]
    fn a_zip_with_two_confs_reads_both() {
        let configs = parse_wg_zip(&zip(TWO)).expect("zip reads");
        assert_eq!(configs.len(), 2);
        assert_eq!(configs[0].0, "wg-a.conf");
        assert_eq!(configs[1].0, "wg-b.conf");
        assert!(configs[0].1.contains("Endpoint = 203.0.113.10:51820"));
        assert!(configs[1].1.contains("Endpoint = 198.51.100.4:51820"));
        assert!(configs[0].1.contains("PersistentKeepalive = 25"));
    }

    #[test]
    fn a_stored_zip_reads_both() {
        let configs = parse_wg_zip(&zip(STORED)).expect("zip reads");
        assert_eq!(configs.len(), 2);
        assert!(configs[1].1.contains("Address = 10.0.1.2/32"));
    }

    #[test]
    fn a_non_conf_entry_is_ignored() {
        let configs = parse_wg_zip(&zip(IGNORED)).expect("zip reads");
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].0, "wg-a.conf");
    }

    #[test]
    fn a_zip_without_a_conf_is_refused() {
        let error = parse_wg_zip(&zip(NOTES)).unwrap_err();
        assert_eq!(error, WgZipError::NoConfigs);
    }

    #[test]
    fn a_zip_with_postup_is_refused() {
        let error = parse_wg_zip(&zip(POSTUP)).unwrap_err();
        assert_eq!(
            error,
            WgZipError::Config(WgConfigError::ForbiddenDirective("PostUp".to_owned()))
        );
    }

    #[test]
    fn a_zip_with_preup_is_refused() {
        let error = parse_wg_zip(&zip(PREUP)).unwrap_err();
        assert_eq!(
            error,
            WgZipError::Config(WgConfigError::ForbiddenDirective("PreUp".to_owned()))
        );
    }

    #[test]
    fn an_oversized_zip_is_refused() {
        let error = parse_wg_zip(&vec![0_u8; MAX_ZIP_BYTES + 1]).unwrap_err();
        assert_eq!(error, WgZipError::TooLarge);
    }

    #[test]
    fn a_zip_with_too_many_entries_is_refused() {
        let error = parse_wg_zip(&zip(MANY)).unwrap_err();
        assert_eq!(error, WgZipError::TooManyEntries);
    }

    #[test]
    fn a_zip_bomb_is_refused() {
        let error = parse_wg_zip(&zip(BOMB)).unwrap_err();
        assert_eq!(error, WgZipError::InflatedTooLarge("wg-a.conf".to_owned()));
    }

    #[test]
    fn garbage_is_not_a_zip() {
        for bytes in [&b""[..], b"PK", b"not a zip at all, really"] {
            assert_eq!(parse_wg_zip(bytes).unwrap_err(), WgZipError::NotZip);
        }
    }
}
