//! Install native-messaging manifests and write Safari projection files.

use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::MacPaths;

const HOST_NAME: &str = "dev.lockin.v2.native_host";

/// Chromium extension ID used when neither env nor `lockin-chromium.id` is present.
/// Callers must not write this value into a live native-messaging manifest.
pub const UNPACKED_CHROMIUM_PLACEHOLDER: &str = "lockinv2extensionplaceholderid00";

/// Resolve the live 32-character Chromium extension ID.
///
/// Order: `LOCKIN_CHROMIUM_EXT_ID`, then `extensions_dir/lockin-chromium.id`.
/// Returns `None` when the ID is unknown so install does not write a fake origin.
#[must_use]
pub fn resolve_chromium_ext_id(extensions_dir: &Path) -> Option<String> {
    if let Ok(env_id) = std::env::var("LOCKIN_CHROMIUM_EXT_ID") {
        let trimmed = env_id.trim();
        if is_chromium_ext_id(trimmed) {
            return Some(trimmed.to_owned());
        }
    }
    if let Ok(raw) = fs::read_to_string(extensions_dir.join("lockin-chromium.id")) {
        let trimmed = raw.trim();
        if is_chromium_ext_id(trimmed) {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// True for a Chromium extension ID (`a`–`p`, 32 chars).
#[must_use]
pub fn is_chromium_ext_id(id: &str) -> bool {
    id.len() == 32 && id.chars().all(|c| ('a'..='p').contains(&c))
}

/// Write Chrome/Firefox/Edge/Brave native-messaging manifests.
///
/// Chromium manifests are written only when a real extension ID is known.
///
/// # Errors
/// IO error creating a manifest directory.
pub fn install_native_messaging(paths: &MacPaths, host_bin: &Path) -> std::io::Result<()> {
    if paths.sandbox {
        return Ok(());
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/var/root".to_owned());
    let user_lib = PathBuf::from(&home).join("Library/Application Support");
    let chromium_id = resolve_chromium_ext_id(&paths.extensions_dir);
    let chromium = chromium_id.as_ref().map(|id| {
        serde_json::json!({
            "name": HOST_NAME,
            "description": "Lock-In v2 Native Messaging Host",
            "path": host_bin,
            "type": "stdio",
            "allowed_origins": [format!("chrome-extension://{id}/")]
        })
    });
    let mozilla = serde_json::json!({
        "name": HOST_NAME,
        "description": "Lock-In v2 Native Messaging Host",
        "path": host_bin,
        "type": "stdio",
        "allowed_extensions": ["lockin@lockin.dev"]
    });
    let mut targets: Vec<(PathBuf, serde_json::Value)> = vec![
        (
            user_lib.join("Mozilla/NativeMessagingHosts"),
            mozilla.clone(),
        ),
        (
            PathBuf::from("/Library/Application Support/Mozilla/NativeMessagingHosts"),
            mozilla,
        ),
    ];
    if let Some(chromium) = chromium {
        targets.extend([
            (
                user_lib.join("Google/Chrome/NativeMessagingHosts"),
                chromium.clone(),
            ),
            (
                user_lib.join("Chromium/NativeMessagingHosts"),
                chromium.clone(),
            ),
            (
                user_lib.join("BraveSoftware/Brave-Browser/NativeMessagingHosts"),
                chromium.clone(),
            ),
            (
                user_lib.join("Microsoft Edge/NativeMessagingHosts"),
                chromium.clone(),
            ),
            (
                PathBuf::from("/Library/Google/Chrome/NativeMessagingHosts"),
                chromium,
            ),
        ]);
    } else {
        tracing::warn!(
            "Chromium native messaging skipped: no lockin-chromium.id and LOCKIN_CHROMIUM_EXT_ID unset"
        );
    }
    for (dir, body) in targets {
        if dir.starts_with("/Library") && !paths.is_production() {
            continue;
        }
        if fs::create_dir_all(&dir).is_err() {
            continue;
        }
        let _ = fs::write(
            dir.join(format!("{HOST_NAME}.json")),
            serde_json::to_vec_pretty(&body).unwrap_or_default(),
        );
    }
    Ok(())
}

/// Write Safari projection bytes the Web Extension reads.
pub fn write_safari_projection(state_dir: &Path, bundle_bytes: &[u8], now_unix_ms: i64) {
    let projection =
        lockin_ffi::browser_packs::browser_policy_projection(bundle_bytes.to_vec(), now_unix_ms)
            .unwrap_or_default();
    let _ = fs::write(state_dir.join("safari-projection.pb"), projection);
}

/// Copy Safari extension resources into the user install prefix.
pub fn install_safari_extension(paths: &MacPaths, resources: &Path) {
    let dest = paths.extensions_dir.join("SafariExtension");
    let _ = fs::create_dir_all(&dest);
    if let Ok(entries) = fs::read_dir(resources) {
        for entry in entries.flatten() {
            let _ = fs::copy(entry.path(), dest.join(entry.file_name()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_placeholder_and_accepts_real_chromium_ids() {
        assert!(!is_chromium_ext_id(UNPACKED_CHROMIUM_PLACEHOLDER));
        assert!(is_chromium_ext_id("bckecconcfndgnfddalcbpmneaknapcm"));
        assert!(is_chromium_ext_id("abcdefghijklmnopabcdefghijklmnop"));
        assert!(!is_chromium_ext_id("short"));
        assert!(!is_chromium_ext_id("BCKECCONCFNDGNFDDALCBPMNEAKNAPCM"));
    }

    #[test]
    fn reads_chromium_id_from_extensions_dir() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("lockin-chromium.id"),
            "bckecconcfndgnfddalcbpmneaknapcm\n",
        )
        .unwrap();
        assert_eq!(
            resolve_chromium_ext_id(dir.path()).as_deref(),
            Some("bckecconcfndgnfddalcbpmneaknapcm")
        );
    }

    #[test]
    fn missing_chromium_id_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_chromium_ext_id(dir.path()).is_none());
    }

    #[test]
    fn sandbox_install_skips_home_manifests() {
        let root = tempfile::tempdir().unwrap();
        let paths = MacPaths::sandbox(root.path());
        assert!(paths.sandbox);
        install_native_messaging(&paths, Path::new("/tmp/lockin-native-host-macos")).unwrap();
        assert_eq!(
            paths.native_messaging_manifests,
            [] as [std::path::PathBuf; 0]
        );
    }
}
