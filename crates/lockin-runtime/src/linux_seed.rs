//! Canonical default `PolicyBundle` seed for Linux (`cap`).
//!
//! Mirrors Android's device startup bundle while populating `LinuxProtections` and
//! desktop-safe `AlwaysOpen` / essential apps so the compositor, portals, and Lock-In
//! itself can never be accidentally locked out.

use lockin_proto::builtin::v1::{AppsConfig, WebConfig};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, LinuxProtections, NetworkProtections, Protections,
};
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::sync::v1::PolicyBundle;

/// Essential Linux desktop components that stay open even under fail-closed sensor blocks or Night.
pub const LINUX_ESSENTIAL_APPS: &[&str] = &[
    "lockin",
    "dev.lockin.lockin",
    "lockin-ui",
    "lockind",
    "lockin-overlay",
    "hyprland",
    "hyprlock",
    "xdg-desktop-portal",
    "xdg-desktop-portal-hyprland",
    "xdg-desktop-portal-gtk",
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
    "hyprpolkitagent",
    "waybar",
    "ags",
    "mako",
    "swaync",
    "dunst",
    "fuzzel",
    "wofi",
    "rofi",
    "walker",
];

/// Default Linux startup bundle with `off` and `device-lock` levels preconfigured.
#[must_use]
pub fn linux_startup_bundle() -> PolicyBundle {
    let essential: Vec<String> = LINUX_ESSENTIAL_APPS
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
                        linux: Some(LinuxProtections {
                            protect_daemon_lifecycle: true,
                            block_unregistered_browsers: true,
                            freeze_policy_files: true,
                            lock_date_time: true,
                            block_torrent_apps: true,
                            enforce_managed_browser_policies: true,
                            block_doh_dot: true,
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
