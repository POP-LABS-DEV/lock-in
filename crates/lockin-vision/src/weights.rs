use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::VisionError;

/// Streams `path` in 64 KiB chunks and verifies its SHA-256 against `expected`
/// without buffering multi-hundred-MB ONNX files in RAM.
pub(crate) fn verify_file(model: &str, path: &Path, expected: &str) -> Result<(), VisionError> {
    if expected.is_empty() {
        return Err(VisionError::Catalog(format!("{model} is missing a sha256")));
    }
    let meta = std::fs::metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            VisionError::Missing {
                model: model.to_owned(),
                path: path.to_path_buf(),
            }
        } else {
            VisionError::io(path, err)
        }
    })?;
    if !meta.is_file() {
        return Err(VisionError::Missing {
            model: model.to_owned(),
            path: path.to_path_buf(),
        });
    }
    let mut file = std::fs::File::open(path).map_err(|err| VisionError::io(path, err))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|err| VisionError::io(path, err))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(VisionError::HashMismatch {
            model: model.to_owned(),
            expected: expected.to_owned(),
            actual,
        });
    }
    Ok(())
}

/// Reads `path` once, rejects symlinks, and returns the bytes only when SHA-256 matches `expected`.
pub(crate) fn read_and_verify(
    model: &str,
    path: &Path,
    expected: &str,
) -> Result<Vec<u8>, VisionError> {
    if expected.is_empty() {
        return Err(VisionError::Catalog(format!("{model} is missing a sha256")));
    }
    let meta = std::fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            VisionError::Missing {
                model: model.to_owned(),
                path: path.to_path_buf(),
            }
        } else {
            VisionError::io(path, err)
        }
    })?;
    if meta.file_type().is_symlink() {
        return Err(VisionError::Catalog(format!(
            "{model} refuses symlink {}",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(VisionError::Missing {
            model: model.to_owned(),
            path: path.to_path_buf(),
        });
    }
    let bytes = std::fs::read(path).map_err(|err| VisionError::io(path, err))?;
    let actual = sha256_bytes(&bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(VisionError::HashMismatch {
            model: model.to_owned(),
            expected: expected.to_owned(),
            actual,
        });
    }
    Ok(bytes)
}

pub(crate) fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::read_and_verify;
    use crate::error::VisionError;
    use sha2::{Digest, Sha256};

    fn hex_sha(bytes: &[u8]) -> String {
        super::hex(&Sha256::digest(bytes))
    }

    #[test]
    fn read_and_verify_accepts_matching_bytes() {
        let dir = std::env::temp_dir().join(format!("lockin-weights-ok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp");
        let path = dir.join("model.onnx");
        std::fs::write(&path, b"abc").expect("write");
        let bytes = read_and_verify("m", &path, &hex_sha(b"abc")).expect("verify");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bytes, b"abc");
    }

    #[test]
    fn read_and_verify_rejects_symlink_and_mismatch() {
        let dir = std::env::temp_dir().join(format!("lockin-weights-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp");
        let real = dir.join("real.onnx");
        std::fs::write(&real, b"abc").expect("write");
        let link = dir.join("link.onnx");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        let symlink_err = read_and_verify("m", &link, &hex_sha(b"abc")).unwrap_err();
        let mismatch = read_and_verify("m", &real, &hex_sha(b"xyz")).unwrap_err();
        let empty = read_and_verify("m", &real, "").unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(symlink_err, VisionError::Catalog(_)));
        assert!(matches!(mismatch, VisionError::HashMismatch { .. }));
        assert!(matches!(empty, VisionError::Catalog(_)));
    }
}
