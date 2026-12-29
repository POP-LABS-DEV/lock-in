//! Filesystem layout for the privileged Mac daemon vs a sandbox/dev run.
//!
//! Production state lives in `/Library/Application Support/Lock-In`. That path is
//! the system Application Support directory, owned by the privileged launchd job.
//! A user-level daemon would use `~/Library/Application Support/Lock-In`; this
//! crate picks the system path so the root daemon, pf, and utun share one store.
//! Dev and tests use [`MacPaths::sandbox`].

use std::path::{Path, PathBuf};

/// Production state directory for the privileged daemon.
pub const PRODUCTION_STATE_DIR: &str = "/Library/Application Support/Lock-In";
/// Production IPC socket.
pub const PRODUCTION_SOCKET: &str = "/var/run/lockin/lockind.sock";

#[derive(Debug, Clone)]
pub struct MacPaths {
    pub state_dir: PathBuf,
    pub socket_path: PathBuf,
    pub protection_active_flag: PathBuf,
    pub source_lease_file: PathBuf,
    pub bin_dir: PathBuf,
    pub launchd_dir: PathBuf,
    pub native_messaging_manifests: Vec<PathBuf>,
    pub overlay_helper: PathBuf,
    pub host_helper: PathBuf,
    pub pf_anchor_file: PathBuf,
    pub extensions_dir: PathBuf,
    pub firefox_policy: PathBuf,
    pub chromium_policy: PathBuf,
    pub brave_policy: PathBuf,
    /// True for [`MacPaths::sandbox`]. Sandbox runs never write the real HOME.
    pub sandbox: bool,
}

impl MacPaths {
    /// Privileged launchd layout.
    #[must_use]
    pub fn production() -> Self {
        let state = PathBuf::from(PRODUCTION_STATE_DIR);
        Self {
            protection_active_flag: state.join("protection-active"),
            source_lease_file: state.join("source-lease.json"),
            pf_anchor_file: state.join("pf.lockin.conf"),
            state_dir: state,
            socket_path: PathBuf::from(PRODUCTION_SOCKET),
            bin_dir: PathBuf::from("/Library/Lock-In/bin"),
            launchd_dir: PathBuf::from("/Library/LaunchDaemons"),
            native_messaging_manifests: production_native_messaging(),
            overlay_helper: PathBuf::from("/Library/Lock-In/bin/lockin-macos-host"),
            host_helper: PathBuf::from("/Library/Lock-In/bin/lockin-macos-host"),
            extensions_dir: PathBuf::from("/Library/Lock-In/extensions"),
            firefox_policy: PathBuf::from("/Library/Application Support/Mozilla/policies.json"),
            chromium_policy: PathBuf::from("/Library/Google/Chrome/NativeMessagingHosts"),
            brave_policy: PathBuf::from("/Library/Application Support/BraveSoftware"),
            sandbox: false,
        }
    }

    /// User-level install: `~/Applications` app, `~/Library/Lock-In/bin`, LaunchAgents.
    #[must_use]
    pub fn user() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_owned());
        let home = PathBuf::from(home);
        let state = home.join("Library/Application Support/Lock-In");
        let lib = home.join("Library/Lock-In");
        Self {
            protection_active_flag: state.join("protection-active"),
            source_lease_file: state.join("source-lease.json"),
            pf_anchor_file: state.join("pf.lockin.conf"),
            socket_path: state.join("lockind.sock"),
            bin_dir: lib.join("bin"),
            launchd_dir: home.join("Library/LaunchAgents"),
            native_messaging_manifests: production_native_messaging(),
            overlay_helper: lib.join("bin/lockin-macos-host"),
            host_helper: lib.join("bin/lockin-macos-host"),
            extensions_dir: lib.join("extensions"),
            firefox_policy: home.join("Library/Application Support/Mozilla/policies.json"),
            chromium_policy: home.join("Library/Application Support/Google/Chrome"),
            brave_policy: home.join("Library/Application Support/BraveSoftware"),
            state_dir: state,
            sandbox: false,
        }
    }

    /// Hermetic paths rooted at `root`. Never touches `/Library` or `/etc`.
    #[must_use]
    pub fn sandbox(root: &Path) -> Self {
        let state = root.join("state");
        Self {
            protection_active_flag: state.join("protection-active"),
            source_lease_file: state.join("source-lease.json"),
            pf_anchor_file: state.join("pf.lockin.conf"),
            socket_path: root.join("lockind.sock"),
            bin_dir: root.join("bin"),
            launchd_dir: root.join("LaunchDaemons"),
            native_messaging_manifests: Vec::new(),
            overlay_helper: root.join("bin/lockin-macos-host"),
            host_helper: root.join("bin/lockin-macos-host"),
            extensions_dir: root.join("extensions"),
            firefox_policy: root.join("firefox-policies.json"),
            chromium_policy: root.join("chromium-policy"),
            brave_policy: root.join("brave-policy"),
            state_dir: state,
            sandbox: true,
        }
    }

    /// True only for the real privileged state directory.
    #[must_use]
    pub fn is_production(&self) -> bool {
        self.state_dir == Path::new(PRODUCTION_STATE_DIR)
    }

    /// Resolves the socket: `LOCKIN_SOCKET`, then production, then sandbox.
    #[must_use]
    pub fn resolve_socket() -> PathBuf {
        if let Ok(env) = std::env::var("LOCKIN_SOCKET")
            && !env.is_empty()
        {
            return PathBuf::from(env);
        }
        let prod = PathBuf::from(PRODUCTION_SOCKET);
        if prod.exists() {
            return prod;
        }
        if let Ok(home) = std::env::var("HOME") {
            let home = PathBuf::from(home);
            let user = home.join("Library/Application Support/Lock-In/lockind.sock");
            if user.exists() {
                return user;
            }
            let sandbox = home.join("Library/Application Support/Lock-In-dev/lockind.sock");
            if sandbox.exists() {
                return sandbox;
            }
            let dev = home.join("Library/Application Support/Lock-In-dev/state/lockind.sock");
            if dev.exists() {
                return dev;
            }
        }
        prod
    }
}

fn production_native_messaging() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/var/root".to_owned());
    let user_lib = PathBuf::from(&home).join("Library/Application Support");
    vec![
        PathBuf::from("/Library/Google/Chrome/NativeMessagingHosts/dev.lockin.v2.native_host.json"),
        PathBuf::from(
            "/Library/Application Support/Chromium/NativeMessagingHosts/dev.lockin.v2.native_host.json",
        ),
        PathBuf::from(
            "/Library/Application Support/BraveSoftware/Brave-Browser/NativeMessagingHosts/dev.lockin.v2.native_host.json",
        ),
        PathBuf::from(
            "/Library/Application Support/Microsoft Edge/NativeMessagingHosts/dev.lockin.v2.native_host.json",
        ),
        PathBuf::from(
            "/Library/Application Support/Mozilla/NativeMessagingHosts/dev.lockin.v2.native_host.json",
        ),
        user_lib.join("Google/Chrome/NativeMessagingHosts/dev.lockin.v2.native_host.json"),
        user_lib.join("Mozilla/NativeMessagingHosts/dev.lockin.v2.native_host.json"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_state_is_system_application_support() {
        let paths = MacPaths::production();
        assert!(paths.is_production());
        assert_eq!(
            paths.state_dir,
            Path::new("/Library/Application Support/Lock-In")
        );
        assert!(!MacPaths::sandbox(Path::new("/tmp/lockin-mac-test")).is_production());
        assert!(MacPaths::sandbox(Path::new("/tmp/lockin-mac-test")).sandbox);
    }

    #[test]
    fn user_socket_is_application_support_lockin() {
        let paths = MacPaths::user();
        assert!(
            paths
                .socket_path
                .ends_with("Library/Application Support/Lock-In/lockind.sock")
        );
        assert!(!paths.sandbox);
    }
}
