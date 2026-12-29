//! Canonical default `PolicyBundle` seed for macOS.
//!
//! Mirrors the Linux desktop seed while populating `MacProtections` and
//! always-open essentials so `Finder`, `Dock`, `loginwindow`, and Lock-In itself
//! cannot be locked out.

use lockin_proto::builtin::v1::{AppsConfig, WebConfig};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, MacProtections, NetworkProtections, Protections,
};
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::sync::v1::PolicyBundle;

/// Essential Mac components that stay open even under fail-closed sensor blocks or Night.
pub const MACOS_ESSENTIAL_APPS: &[&str] = &[
    "chrisalexanderpop.lockin.app",
    "lockin",
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.loginwindow",
    "com.apple.systemuiserver",
    "com.apple.WindowManager",
    "com.apple.controlcenter",
    "com.apple.notificationcenterui",
];

/// Default macOS startup bundle with `off` and `device-lock` levels preconfigured.
#[must_use]
pub fn macos_startup_bundle() -> PolicyBundle {
    let essential: Vec<String> = MACOS_ESSENTIAL_APPS
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    PolicyBundle {
        revision: 1,
        commitment: Some(Commitment {
            active_level_id: "off".to_owned(),
            levels: vec![
                CommitmentLevel {
                    id: "off".to_owned(),
                    title: "Off".to_owned(),
                    summary: "No device lock. Rules can be edited freely.".to_owned(),
                    rank: 0,
                    ..CommitmentLevel::default()
                },
                CommitmentLevel {
                    id: "device-lock".to_owned(),
                    title: "Protected".to_owned(),
                    summary: "Daemon self-protection, managed browser policies, and locked edits."
                        .to_owned(),
                    rank: 1,
                    protections: Some(Protections {
                        macos: Some(MacProtections {
                            protect_daemon_lifecycle: true,
                            block_unregistered_browsers: true,
                            freeze_policy_files: true,
                            lock_date_time: true,
                            enforce_managed_browser_policies: true,
                            block_doh_dot: true,
                            require_accessibility: true,
                            require_screen_recording: false,
                            source_roots: Vec::new(),
                        }),
                        network: Some(NetworkProtections {
                            require_vpn: false,
                            lock_private_dns: true,
                            guard_upstreams: true,
                            fallback_requires_full_vpn: false,
                            block_browser_vpn_extensions: false,
                        }),
                        ..Protections::default()
                    }),
                    ..CommitmentLevel::default()
                },
            ],
            ..Commitment::default()
        }),
        apps: Some(AppsConfig {
            essential_app_ids: essential.clone(),
            pinned_open_app_ids: essential,
            ..AppsConfig::default()
        }),
        web: Some(WebConfig {
            require_extension: false,
            ..WebConfig::default()
        }),
        network: Some(NetworkPolicy {
            mode: i32::from(NetworkMode::DnsOnly),
            strip_ech: true,
            ..NetworkPolicy::default()
        }),
        ..PolicyBundle::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_seed_keeps_finder_dock_and_lockin_open() {
        let bundle = macos_startup_bundle();
        let apps = bundle.apps.expect("apps");
        for id in [
            "com.apple.finder",
            "com.apple.dock",
            "com.apple.loginwindow",
            "chrisalexanderpop.lockin.app",
        ] {
            assert!(apps.essential_app_ids.iter().any(|got| got == id), "{id}");
        }
        let level = bundle
            .commitment
            .expect("commitment")
            .levels
            .into_iter()
            .find(|level| level.id == "device-lock")
            .expect("device-lock");
        let macos = level
            .protections
            .expect("protections")
            .macos
            .expect("macos");
        assert!(macos.protect_daemon_lifecycle);
        assert!(macos.block_doh_dot);
    }
}
