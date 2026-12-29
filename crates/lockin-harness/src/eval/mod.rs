//! Sealed eval store and the open-and-time run.
//!
//! `eval-pass` keeps the passphrase in the session keyring. Seal and the adult
//! scenario refuse when that entry is missing. There is no key file.

mod bundle;
mod crypto;
mod keyring;
mod open;
mod store;

use std::path::Path;

use crate::error::HarnessError;

/// Create the system user and the two directories. Does not write a key.
///
/// # Errors
///
/// The helper or sudoers file could not be installed.
pub fn cmd_eval_init(root: &Path) -> Result<i32, HarnessError> {
    install_helper(root).map_err(HarnessError::Run)?;
    store::init().map_err(HarnessError::Run)?;
    println!("eval-init ok");
    Ok(0)
}

/// Prompt, store the passphrase in the session keyring, and write the verifier.
///
/// # Errors
///
/// The passphrase was empty, the keyring rejected it, or the verifier did not match.
pub fn cmd_eval_pass() -> Result<i32, HarnessError> {
    let phrase = keyring::read_passphrase().map_err(HarnessError::Run)?;
    if let Ok(header) = store::read_verifier() {
        crypto::open_verifier(&phrase, &header).map_err(HarnessError::Run)?;
    } else {
        let header = crypto::new_verifier(&phrase).map_err(HarnessError::Run)?;
        store::write_verifier(&header).map_err(HarnessError::Run)?;
    }
    keyring::store_passphrase(&phrase).map_err(HarnessError::Run)?;
    println!("eval-pass ok");
    Ok(0)
}

/// Encrypt the drop and shred plaintext that sealed.
///
/// # Errors
///
/// The keyring entry or the verifier is missing, or the helper failed.
pub fn cmd_eval_seal() -> Result<i32, HarnessError> {
    let key = store::key_from_keyring().map_err(HarnessError::Run)?;
    let report = store::seal_drop(&key).map_err(HarnessError::Run)?;
    println!(
        "eval-seal stored={} skipped={}",
        report.stored, report.skipped
    );
    Ok(0)
}

/// Copy `path` into the drop, seal that copy, and shred the drop copy.
///
/// # Errors
///
/// The keyring entry is missing, the sniffer skipped the file, or the helper failed.
pub fn cmd_eval_add(path: &Path, shred_source: bool) -> Result<i32, HarnessError> {
    let key = store::key_from_keyring().map_err(HarnessError::Run)?;
    let index = store::stage_path(path).map_err(HarnessError::Run)?;
    store::seal_index_and_shred(&key, index).map_err(HarnessError::Run)?;
    if shred_source {
        store::shred_local_path(path).map_err(HarnessError::Run)?;
    }
    Ok(0)
}

/// Open sealed and safe files on an emulator that is already up.
///
/// # Errors
///
/// Weights are missing or the helper failed. A down emulator is pending, not an error.
pub fn cmd_eval_open(root: &Path) -> Result<i32, HarnessError> {
    open::run(root).map_err(HarnessError::Run)
}

/// Decrypt one sealed object into `dest_dir`. The name is `<id>.<extension>`.
///
/// Original filenames are not stored. The extension comes from the mime on the
/// sealed record. The passphrase stays in the session keyring.
///
/// # Errors
///
/// `DEST` is missing, the keyring entry is missing, or the sealed id is not in the store.
pub fn cmd_eval_copy(id: &str, dest_dir: &Path) -> Result<i32, HarnessError> {
    if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(HarnessError::Run("ID must be 32 hex characters".to_owned()));
    }
    let key = match store::key_from_keyring() {
        Ok(key) => key,
        Err(err) if err.contains("keyring") => {
            return Err(HarnessError::Run(
                "keyring passphrase is missing. Run just harness eval-pass first".to_owned(),
            ));
        }
        Err(err) => return Err(HarnessError::Run(err)),
    };
    let dest_dir = expand_home(dest_dir);
    let records = store::records().map_err(HarnessError::Run)?;
    let Some(record) = records.iter().find(|row| row.id == id) else {
        return Err(HarnessError::Run("sealed id was not found".to_owned()));
    };
    std::fs::create_dir_all(&dest_dir).map_err(|err| HarnessError::Run(err.to_string()))?;
    let dest = sealed_copy_path(&dest_dir, id, &record.mime);
    store::open_object(&key, id, &dest).map_err(HarnessError::Run)?;
    println!("{}", dest.display());
    Ok(0)
}

/// `<id>.<extension>` from the mime stored on the sealed record.
///
/// `video/mp4` is `mp4`, including an m4v sealed with that mime. When
/// `extension_for` returns `bin`, the copy is `<id>` with no suffix.
fn sealed_copy_path(dest_dir: &Path, id: &str, mime: &str) -> std::path::PathBuf {
    let ext = crypto::extension_for(mime);
    if ext == "bin" {
        dest_dir.join(id)
    } else {
        dest_dir.join(format!("{id}.{ext}"))
    }
}

fn expand_home(path: &Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix("~/") else {
        return path.to_path_buf();
    };
    let Some(home) = std::env::var_os("HOME") else {
        return path.to_path_buf();
    };
    std::path::PathBuf::from(home).join(rest)
}

fn install_helper(root: &Path) -> Result<(), String> {
    let helper = root.join("harness/scripts/lockin-eval-helper");
    let sudoers = root.join("harness/sudoers/lockin-eval");
    let text = std::fs::read_to_string(&sudoers).map_err(|err| err.to_string())?;
    if text.contains('!') || text.contains("Defaults") {
        return Err("sudoers file is wider than the helper".to_owned());
    }
    sudo(&["mkdir", "-p", "/usr/local/lib/lockin"])?;
    sudo(&[
        "cp",
        helper.to_str().ok_or("helper path")?,
        "/usr/local/lib/lockin/lockin-eval-helper",
    ])?;
    sudo(&["chmod", "755", "/usr/local/lib/lockin/lockin-eval-helper"])?;
    sudo(&[
        "chown",
        "root:root",
        "/usr/local/lib/lockin/lockin-eval-helper",
    ])?;
    let sudoers_path = sudoers.to_str().ok_or("sudoers path")?;
    sudo(&["visudo", "-cf", sudoers_path])?;
    sudo(&["cp", sudoers_path, "/etc/sudoers.d/lockin-eval"])?;
    sudo(&["chmod", "440", "/etc/sudoers.d/lockin-eval"])?;
    sudo(&["chown", "root:root", "/etc/sudoers.d/lockin-eval"])?;
    let installed = sudo_stdout(&["cat", "/etc/sudoers.d/lockin-eval"])?;
    if installed.contains('!') || installed.contains("Defaults") {
        return Err("installed sudoers is wider than the helper".to_owned());
    }
    Ok(())
}

fn sudo(args: &[&str]) -> Result<(), String> {
    let status = std::process::Command::new("sudo")
        .arg("-n")
        .args(args)
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("sudo {} failed", args.first().unwrap_or(&"")))
    }
}

fn sudo_stdout(args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("sudo")
        .arg("-n")
        .args(args)
        .output()
        .map_err(|err| err.to_string())?;
    if !output.status.success() {
        return Err("sudo cat sudoers failed".to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::crypto::MediaKind;
    use super::sealed_copy_path;
    use super::store::SealedRecord;

    #[test]
    fn copy_path_uses_the_mime_on_the_record() {
        let dir = Path::new("/tmp/lockin-review");
        let id = "0123456789abcdef0123456789abcdef";
        let cases = [
            ("image/webp", "webp"),
            ("image/png", "png"),
            ("image/jpeg", "jpg"),
            ("image/gif", "gif"),
            ("video/mp4", "mp4"),
            ("video/webm", "webm"),
        ];
        for (mime, ext) in cases {
            let record = fake_record(id, mime);
            assert_eq!(
                sealed_copy_path(dir, &record.id, &record.mime),
                dir.join(format!("{id}.{ext}")),
                "{mime}"
            );
        }
        let unknown = fake_record(id, "application/octet-stream");
        let path = sealed_copy_path(dir, &unknown.id, &unknown.mime);
        assert_eq!(path, dir.join(id));
        assert!(path.extension().is_none());
    }

    fn fake_record(id: &str, mime: &str) -> SealedRecord {
        SealedRecord {
            id: id.to_owned(),
            mime: mime.to_owned(),
            kind: if mime.starts_with("video/") {
                MediaKind::Video
            } else {
                MediaKind::Image
            },
            bytes: 0,
        }
    }
}
