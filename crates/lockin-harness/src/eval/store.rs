//! Talks to the sudo helper. The helper never receives the passphrase.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use rand::RngCore;
use zeroize::Zeroizing;

use super::crypto::{self, MediaKind, Sniffed};

const HELPER: &str = "/usr/local/lib/lockin/lockin-eval-helper";

pub(crate) struct SealedRecord {
    pub id: String,
    pub mime: String,
    pub kind: MediaKind,
    pub bytes: u64,
}

fn run(user: &str, command: &str, stdin: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new("sudo")
        .args(["-n", "-u", user, "--", HELPER, command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("sudo {command}: {err}"))?;
    if let Some(mut pipe) = child.stdin.take() {
        pipe.write_all(stdin).map_err(|err| err.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("sudo {command}: {err}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let err = err.trim();
        if err.is_empty() {
            return Err(format!("sudo {command} failed"));
        }
        return Err(format!("sudo {command}: {err}"));
    }
    Ok(output.stdout)
}

pub(crate) fn init() -> Result<(), String> {
    let out = run("root", "init", b"")?;
    let text = String::from_utf8_lossy(&out);
    if !text.contains("eval-init ok") {
        return Err("eval-init did not confirm".to_owned());
    }
    Ok(())
}

pub(crate) fn write_verifier(bytes: &[u8]) -> Result<(), String> {
    let mut stdin = format!("{}\n", bytes.len()).into_bytes();
    stdin.extend_from_slice(bytes);
    let out = run("lockin-eval", "write-verifier", &stdin)?;
    if !String::from_utf8_lossy(&out).contains("verifier") {
        return Err("verifier was not stored".to_owned());
    }
    Ok(())
}

pub(crate) fn read_verifier() -> Result<Vec<u8>, String> {
    let bytes = run("lockin-eval", "read-verifier", b"")?;
    if bytes.is_empty() {
        return Err("verifier missing".to_owned());
    }
    Ok(bytes)
}

pub(crate) fn key_from_keyring() -> Result<Zeroizing<[u8; 32]>, String> {
    let phrase = super::keyring::load_passphrase()?;
    let header = read_verifier()?;
    crypto::open_verifier(&phrase, &header)
}

pub(crate) fn list_drop() -> Result<Vec<u64>, String> {
    let out = run("lockin-eval", "list", b"")?;
    let text = String::from_utf8_lossy(&out);
    let mut sizes = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let _index = parts.next().ok_or("list line")?;
        let size = parts
            .next()
            .ok_or("list size")?
            .parse::<u64>()
            .map_err(|_| "list size".to_owned())?;
        sizes.push(size);
    }
    Ok(sizes)
}

pub(crate) fn records() -> Result<Vec<SealedRecord>, String> {
    let out = run("lockin-eval", "records", b"")?;
    let text = String::from_utf8_lossy(&out);
    let mut rows = Vec::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let id = parts.next().ok_or("record id")?.to_owned();
        let mime = parts.next().ok_or("record mime")?.to_owned();
        let bytes = parts
            .next()
            .ok_or("record size")?
            .parse::<u64>()
            .map_err(|_| "record size".to_owned())?;
        let kind = match mime.as_str() {
            "image/jpeg" | "image/png" | "image/gif" | "image/webp" => MediaKind::Image,
            "video/mp4" | "video/webm" => MediaKind::Video,
            _ => continue,
        };
        rows.push(SealedRecord {
            id,
            mime,
            kind,
            bytes,
        });
    }
    Ok(rows)
}

/// Seal whatever is currently in the drop. Unknown magic is held, not guessed.
pub(crate) fn seal_drop(key: &[u8; 32]) -> Result<SealReport, String> {
    let mut report = SealReport::default();
    loop {
        let sizes = list_drop()?;
        if sizes.is_empty() {
            break;
        }
        let size = sizes[0];
        match seal_index(key, 0)? {
            SealOne::Stored { id, mime } => {
                run("lockin-eval", "shred", b"index 0\n")?;
                report.stored += 1;
                println!("sealed id={id} mime={mime} bytes={size}");
            }
            SealOne::Unknown => {
                run("lockin-eval", "hold", b"0\n")?;
                report.skipped += 1;
                println!("skipped unknown magic bytes={size}");
            }
        }
    }
    Ok(report)
}

#[derive(Default)]
pub(crate) struct SealReport {
    pub stored: u32,
    pub skipped: u32,
}

enum SealOne {
    Stored { id: String, mime: String },
    Unknown,
}

fn seal_index(key: &[u8; 32], index: u32) -> Result<SealOne, String> {
    let mut child = Command::new("sudo")
        .args(["-n", "-u", "lockin-eval", "--", HELPER, "stream"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("sudo stream: {err}"))?;
    if let Some(mut pipe) = child.stdin.take() {
        writeln!(pipe, "{index}").map_err(|err| err.to_string())?;
    }
    let stdout = child.stdout.take().ok_or("stream stdout")?;
    let sniffed = seal_from_reader(key, stdout)?;
    let output = child
        .wait_with_output()
        .map_err(|err| format!("sudo stream: {err}"))?;
    if !output.status.success() {
        return Err("sudo stream failed".to_owned());
    }
    Ok(sniffed)
}

fn seal_from_reader<R: Read>(key: &[u8; 32], mut reader: R) -> Result<SealOne, String> {
    let mut header = [0_u8; 64];
    let n = read_some(&mut reader, &mut header)?;
    let Some(sniffed) = crypto::sniff(&header[..n]) else {
        drain(reader)?;
        return Ok(SealOne::Unknown);
    };
    let cipher_path = std::env::temp_dir().join(format!(
        "lockin-seal-{}-{}.bin",
        std::process::id(),
        random_id()
    ));
    let mut cipher = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&cipher_path)
        .map_err(|err| err.to_string())?;
    let prefix = std::io::Cursor::new(header[..n].to_vec());
    let chained = prefix.chain(reader);
    let sealed = crypto::seal_stream(key, chained, &mut cipher);
    cipher.flush().ok();
    drop(cipher);
    let result = sealed.and_then(|()| put_file(&cipher_path, &sniffed));
    let _ = shred_local(&cipher_path);
    result
}

fn put_file(path: &Path, sniffed: &Sniffed) -> Result<SealOne, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let len = file.metadata().map_err(|err| err.to_string())?.len();
    let id = random_id();
    let mut child = Command::new("sudo")
        .args(["-n", "-u", "lockin-eval", "--", HELPER, "put"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("sudo put: {err}"))?;
    {
        let stdin = child.stdin.as_mut().ok_or("put stdin")?;
        write!(stdin, "{id}\n{}\n{len}\n", sniffed.mime).map_err(|err| err.to_string())?;
        let mut file = file;
        std::io::copy(&mut file, stdin).map_err(|err| err.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("sudo put: {err}"))?;
    if !output.status.success() {
        return Err("sudo put failed".to_owned());
    }
    Ok(SealOne::Stored {
        id,
        mime: sniffed.mime.clone(),
    })
}

pub(crate) fn stage_path(path: &Path) -> Result<u32, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let len = file.metadata().map_err(|err| err.to_string())?.len();
    let mut child = Command::new("sudo")
        .args(["-n", "-u", "lockin-eval", "--", HELPER, "stage"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("sudo stage: {err}"))?;
    {
        let stdin = child.stdin.as_mut().ok_or("stage stdin")?;
        writeln!(stdin, "{len}").map_err(|err| err.to_string())?;
        let mut file = file;
        std::io::copy(&mut file, stdin).map_err(|err| err.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("sudo stage: {err}"))?;
    if !output.status.success() {
        return Err("sudo stage failed".to_owned());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse::<u32>()
        .map_err(|_| "stage index".to_owned())
}

/// Seal one drop index and shred that plaintext. Other drop files stay.
pub(crate) fn seal_index_and_shred(key: &[u8; 32], index: u32) -> Result<(), String> {
    match seal_index(key, index)? {
        SealOne::Stored { id, mime } => {
            let command = format!("index {index}\n");
            run("lockin-eval", "shred", command.as_bytes())?;
            println!("sealed id={id} mime={mime}");
            Ok(())
        }
        SealOne::Unknown => {
            let command = format!("{index}\n");
            run("lockin-eval", "hold", command.as_bytes())?;
            Err("sniffer skipped the file".to_owned())
        }
    }
}

/// Decrypt one object to `dest`. The caller shreds `dest`.
pub(crate) fn open_object(key: &[u8; 32], id: &str, dest: &Path) -> Result<(), String> {
    if id.len() != 32
        || !id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("bad id".to_owned());
    }
    let mut child = Command::new("sudo")
        .args(["-n", "-u", "lockin-eval", "--", HELPER, "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("sudo cat: {err}"))?;
    if let Some(mut pipe) = child.stdin.take() {
        writeln!(pipe, "{id}").map_err(|err| err.to_string())?;
    }
    let stdout = child.stdout.take().ok_or("cat stdout")?;
    let mut plain = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(dest)
        .map_err(|err| err.to_string())?;
    let opened = crypto::open_stream(key, stdout, &mut plain);
    plain.flush().ok();
    drop(plain);
    let output = child
        .wait_with_output()
        .map_err(|err| format!("sudo cat: {err}"))?;
    if opened.is_err() || !output.status.success() {
        let _ = shred_local(dest);
        return Err("decrypt failed".to_owned());
    }
    Ok(())
}

fn random_id() -> String {
    let mut bytes = [0_u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex_bytes(&bytes)
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn read_some<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, String> {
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

fn drain<R: Read>(mut reader: R) -> Result<(), String> {
    let mut sink = vec![0_u8; 64 * 1024];
    loop {
        match reader.read(&mut sink) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.to_string()),
        }
    }
}

fn shred_local(path: &Path) -> Result<(), String> {
    let status = Command::new("shred")
        .args(["-u", "-n", "1"])
        .arg(path)
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(path);
        Err("shred failed".to_owned())
    }
}

pub(crate) fn shred_local_path(path: &Path) -> Result<(), String> {
    shred_local(path)
}
