//! Peer authentication via `SO_PEERCRED` + `/proc/<pid>/exe` classification.
//! Missing credentials fail closed; they are never treated as uid 0.

use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerClass {
    Ui,
    NativeHost,
    Tray,
    Overlay,
    LocalDev,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub uid: u32,
    pub pid: Option<u32>,
    pub exe: String,
    pub class: PeerClass,
}

impl PeerInfo {
    #[must_use]
    pub fn classify(uid: u32, pid: Option<u32>, production: bool) -> Self {
        let exe = pid
            .and_then(|p| fs::read_link(format!("/proc/{p}/exe")).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let class = classify_exe(&exe, production);
        Self {
            uid,
            pid,
            exe,
            class,
        }
    }

    #[must_use]
    pub fn can_invoke_ui(&self, production: bool) -> bool {
        if !production {
            return true;
        }
        matches!(
            self.class,
            PeerClass::Ui | PeerClass::Tray | PeerClass::LocalDev
        )
    }

    #[must_use]
    pub fn can_native_host(&self, production: bool) -> bool {
        if !production {
            return true;
        }
        matches!(self.class, PeerClass::NativeHost | PeerClass::LocalDev)
    }

    #[must_use]
    pub fn can_watch_events(&self, production: bool) -> bool {
        if !production {
            return true;
        }
        matches!(
            self.class,
            PeerClass::Ui | PeerClass::Tray | PeerClass::Overlay | PeerClass::LocalDev
        )
    }
}

/// True when `uid` is root, the active session user, or (non-production) this daemon.
#[must_use]
pub fn uid_allowed(uid: u32, session_uid: Option<u32>, production: bool) -> bool {
    if uid == 0 {
        return true;
    }
    if session_uid == Some(uid) {
        return true;
    }
    if !production {
        let daemon = fs::metadata("/proc/self")
            .ok()
            .map(|meta| std::os::unix::fs::MetadataExt::uid(&meta));
        return daemon == Some(uid);
    }
    false
}

/// Classifies a peer binary path into its authorized IPC role.
#[must_use]
pub fn classify_exe(exe_path: &str, production: bool) -> PeerClass {
    let clean = exe_path.strip_suffix(" (deleted)").unwrap_or(exe_path);
    if production {
        return match clean {
            "/usr/bin/lockin" | "/usr/lib/lockin/lockin" | "/usr/lib/lockin/app/lockin" => {
                PeerClass::Ui
            }
            "/usr/lib/lockin/lockin-native-host" | "/usr/bin/lockin-native-host" => {
                PeerClass::NativeHost
            }
            "/usr/bin/lockin-tray" | "/usr/lib/lockin/lockin-tray" => PeerClass::Tray,
            "/usr/lib/lockin/lockin-overlay" | "/usr/bin/lockin-overlay" => PeerClass::Overlay,
            _ => PeerClass::Unknown,
        };
    }
    let name = Path::new(clean)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    match name {
        "lockin" => PeerClass::Ui,
        "lockin-native-host" => PeerClass::NativeHost,
        "lockin-tray" => PeerClass::Tray,
        "lockin-overlay" => PeerClass::Overlay,
        _ => PeerClass::LocalDev,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_rejects_spoofed_temp_binary_for_native_host_and_ui() {
        assert_eq!(
            classify_exe("/usr/lib/lockin/lockin-native-host", true),
            PeerClass::NativeHost
        );
        assert_eq!(
            classify_exe("/usr/lib/lockin/app/lockin", true),
            PeerClass::Ui
        );
        assert_eq!(classify_exe("/tmp/evil-bin", true), PeerClass::Unknown);
        assert_eq!(classify_exe("/tmp/lockin", true), PeerClass::Unknown);
        assert_eq!(
            classify_exe("/home/alice/.local/share/lockin-v2/bundle/lockin", true),
            PeerClass::Unknown
        );
        assert_eq!(classify_exe("/tmp/evil-bin", false), PeerClass::LocalDev);
        assert_eq!(classify_exe("/tmp/lockin", false), PeerClass::Ui);
    }

    #[test]
    fn uid_zero_is_allowed_so_missing_credentials_must_not_default_to_root() {
        assert!(uid_allowed(0, Some(1000), true));
        assert!(!uid_allowed(1001, Some(1000), true));
    }
}
