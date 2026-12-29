//! Default PolicyBundle seed for a Mac that has never stored a policy.

use lockin_proto::builtin::v1::{AppsConfig, WebConfig};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, MacProtections, NetworkProtections, Protections,
};
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::sync::v1::PolicyBundle;

use crate::window::ESSENTIAL_APPS;

/// Startup bundle with Off and Protected levels.
#[must_use]
pub fn macos_startup_bundle() -> PolicyBundle {
    let essential: Vec<String> = ESSENTIAL_APPS.iter().map(|s| (*s).to_owned()).collect();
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
                    summary: "Daemon self-protection, policy file lock, and locked edits."
                        .to_owned(),
                    rank: 1,
                    protections: Some(Protections {
                        macos: Some(MacProtections {
                            protect_daemon_lifecycle: true,
                            freeze_policy_files: true,
                            lock_date_time: true,
                            enforce_managed_browser_policies: true,
                            block_doh_dot: true,
                            require_accessibility: true,
                            require_screen_recording: false,
                            block_unregistered_browsers: true,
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
