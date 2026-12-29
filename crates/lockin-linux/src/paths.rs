//! Filesystem layout for production root `lockind` vs unprivileged `lockind-dev` / tests.
//!
//! Only `is_production() == true` (`state_dir == /var/lib/lockin`) touches host systemd,
//! sudoers, polkit, cron, `chattr +i`, or browser enterprise policies.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct LinuxPaths {
    pub state_dir: PathBuf,
    pub socket_path: PathBuf,
    pub protection_active_flag: PathBuf,
    pub source_lease_file: PathBuf,
    pub overwrite_manifest_file: PathBuf,
    pub keystore_seal_file: PathBuf,
    pub pacman_hook_file: PathBuf,
    pub bin_dir: PathBuf,
    pub systemd_unit_dir: PathBuf,
    pub systemd_etc_dir: PathBuf,
    pub native_messaging_manifests: Vec<PathBuf>,
    pub systemd_lockind_dropin: PathBuf,
    pub systemd_watchdog_dropin: PathBuf,
    pub cron_watchdog_file: PathBuf,
    pub sudoers_file: PathBuf,
    pub polkit_file: PathBuf,
    pub extensions_dir: PathBuf,
    pub firefox_policy: PathBuf,
    pub librewolf_policy: PathBuf,
    pub zen_policy_candidates: Vec<PathBuf>,
    pub chrome_policy: PathBuf,
    pub chromium_policy: PathBuf,
    pub brave_policy: PathBuf,
    pub edge_policy: PathBuf,
    pub vivaldi_policy: PathBuf,
    pub lib_dir: PathBuf,
    pub models_catalog: PathBuf,
    pub vision_weights_dir: PathBuf,
    pub grab_helper: PathBuf,
}

impl LinuxPaths {
    /// Production Arch/systemd host paths.
    #[must_use]
    pub fn production() -> Self {
        Self {
            state_dir: PathBuf::from("/var/lib/lockin"),
            socket_path: PathBuf::from("/run/lockin/lockind.sock"),
            protection_active_flag: PathBuf::from("/var/lib/lockin/protection-active"),
            source_lease_file: PathBuf::from("/var/lib/lockin/source-lease.json"),
            overwrite_manifest_file: PathBuf::from("/var/lib/lockin/app-overwrite-manifest.json"),
            keystore_seal_file: PathBuf::from("/var/lib/lockin/keystore-seal.json"),
            pacman_hook_file: PathBuf::from("/etc/pacman.d/hooks/10-lockin-protect.hook"),
            bin_dir: PathBuf::from("/usr/bin"),
            systemd_unit_dir: PathBuf::from("/usr/lib/systemd/system"),
            systemd_etc_dir: PathBuf::from("/etc/systemd/system"),
            native_messaging_manifests: vec![
                PathBuf::from(
                    "/usr/lib/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json",
                ),
                PathBuf::from(
                    "/usr/lib/librewolf/native-messaging-hosts/dev.lockin.v2.native_host.json",
                ),
                PathBuf::from(
                    "/etc/chromium/native-messaging-hosts/dev.lockin.v2.native_host.json",
                ),
                PathBuf::from(
                    "/etc/opt/chrome/native-messaging-hosts/dev.lockin.v2.native_host.json",
                ),
                PathBuf::from("/etc/brave/native-messaging-hosts/dev.lockin.v2.native_host.json"),
                PathBuf::from("/etc/vivaldi/native-messaging-hosts/dev.lockin.v2.native_host.json"),
                PathBuf::from(
                    "/etc/opt/edge/native-messaging-hosts/dev.lockin.v2.native_host.json",
                ),
            ],
            systemd_lockind_dropin: PathBuf::from(
                "/etc/systemd/system/lockind.service.d/lockin-protect.conf",
            ),
            systemd_watchdog_dropin: PathBuf::from(
                "/etc/systemd/system/lockind-watchdog.service.d/lockin-protect.conf",
            ),
            cron_watchdog_file: PathBuf::from("/etc/cron.d/lockin-watchdog"),
            sudoers_file: PathBuf::from("/etc/sudoers.d/99-lockin"),
            polkit_file: PathBuf::from("/etc/polkit-1/rules.d/49-lockin.rules"),
            extensions_dir: PathBuf::from("/usr/lib/lockin/extensions"),
            firefox_policy: PathBuf::from("/etc/firefox/policies/policies.json"),
            librewolf_policy: PathBuf::from("/etc/librewolf/policies/policies.json"),
            zen_policy_candidates: vec![
                PathBuf::from("/opt/zen-browser-bin/distribution/policies.json"),
                PathBuf::from("/usr/lib/zen-browser/distribution/policies.json"),
            ],
            chrome_policy: PathBuf::from("/etc/opt/chrome/policies/managed/lockin.json"),
            chromium_policy: PathBuf::from("/etc/chromium/policies/managed/lockin.json"),
            brave_policy: PathBuf::from("/etc/brave/policies/managed/lockin.json"),
            edge_policy: PathBuf::from("/etc/opt/edge/policies/managed/lockin.json"),
            vivaldi_policy: PathBuf::from("/etc/vivaldi/policies/managed/lockin.json"),
            lib_dir: PathBuf::from("/usr/lib/lockin"),
            models_catalog: PathBuf::from("/usr/lib/lockin/models.toml"),
            vision_weights_dir: PathBuf::from("/var/lib/lockin/vision/weights"),
            grab_helper: PathBuf::from("/usr/lib/lockin/lockin-grab"),
        }
    }

    /// Hermetic unprivileged dev/test paths rooted inside `root`. Never touches host `/etc`.
    #[must_use]
    pub fn sandbox(root: &Path) -> Self {
        let etc = root.join("etc");
        Self {
            state_dir: root.join("state"),
            socket_path: root.join("lockind.sock"),
            protection_active_flag: root.join("state/protection-active"),
            source_lease_file: root.join("state/source-lease.json"),
            overwrite_manifest_file: root.join("state/app-overwrite-manifest.json"),
            keystore_seal_file: root.join("state/keystore-seal.json"),
            pacman_hook_file: etc.join("pacman.d/hooks/10-lockin-protect.hook"),
            bin_dir: root.join("bin"),
            systemd_unit_dir: root.join("usr-lib-systemd"),
            systemd_etc_dir: etc.join("systemd"),
            native_messaging_manifests: Vec::new(),
            systemd_lockind_dropin: etc.join("systemd/lockind.service.d/lockin-protect.conf"),
            systemd_watchdog_dropin: etc
                .join("systemd/lockind-watchdog.service.d/lockin-protect.conf"),
            cron_watchdog_file: etc.join("cron.d/lockin-watchdog"),
            sudoers_file: etc.join("sudoers.d/99-lockin"),
            polkit_file: etc.join("polkit-1/rules.d/49-lockin.rules"),
            extensions_dir: root.join("extensions"),
            firefox_policy: etc.join("firefox/policies/policies.json"),
            librewolf_policy: etc.join("librewolf/policies/policies.json"),
            zen_policy_candidates: vec![etc.join("zen/distribution/policies.json")],
            chrome_policy: etc.join("opt/chrome/policies/managed/lockin.json"),
            chromium_policy: etc.join("chromium/policies/managed/lockin.json"),
            brave_policy: etc.join("brave/policies/managed/lockin.json"),
            edge_policy: etc.join("opt/edge/policies/managed/lockin.json"),
            vivaldi_policy: etc.join("vivaldi/policies/managed/lockin.json"),
            lib_dir: root.join("lib"),
            models_catalog: root.join("lib/models.toml"),
            vision_weights_dir: root.join("state/vision/weights"),
            grab_helper: root.join("lib/lockin-grab"),
        }
    }

    /// True only when running against real host `/var/lib/lockin`.
    #[must_use]
    pub fn is_production(&self) -> bool {
        self.state_dir == Path::new("/var/lib/lockin")
    }

    /// Resolves `models.toml`, preferring the configured path and falling back to repo dev paths.
    #[must_use]
    pub fn resolve_models_catalog(&self) -> Option<PathBuf> {
        if self.models_catalog.is_file() {
            return Some(self.models_catalog.clone());
        }
        let dev_cwd = PathBuf::from("catalog/models.toml");
        if dev_cwd.is_file() {
            return Some(dev_cwd);
        }
        None
    }

    /// Resolves `lockin-grab`, preferring the configured path and falling back to dev build paths.
    #[must_use]
    pub fn resolve_grab_helper(&self) -> Option<PathBuf> {
        if self.grab_helper.is_file() {
            return Some(self.grab_helper.clone());
        }
        let dev_cwd = PathBuf::from("crates/lockin-linux/native/grab/lockin-grab");
        if dev_cwd.is_file() {
            return Some(dev_cwd);
        }
        None
    }
}
