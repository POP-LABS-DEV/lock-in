//! Canonical default `PolicyBundle` seed for iOS.
//!
//! Always-open essentials keep `SpringBoard` and Lock-In itself available.
//! Screen Time / VPN enforcement is owned by the iPhone enforcer, not this seed.

use lockin_proto::builtin::v1::{AppsConfig, WebConfig};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, IosProtections, NetworkProtections, Protections,
};
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::sync::v1::PolicyBundle;

/// Essential iOS components that stay open even under fail-closed sensor blocks or Night.
pub const IOS_ESSENTIAL_APPS: &[&str] = &[
    "chrisalexanderpop.lockin.app",
    "com.apple.springboard",
    "com.apple.Preferences",
    "com.apple.mobilephone",
    "com.apple.MobileSMS",
    "com.apple.InCallService",
];

/// Default iOS startup bundle with `off` and `device-lock` levels preconfigured.
#[must_use]
pub fn ios_startup_bundle() -> PolicyBundle {
    let essential: Vec<String> = IOS_ESSENTIAL_APPS.iter().map(|s| (*s).to_owned()).collect();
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
                    summary: "Screen Time lock, Safari extension, and VPN where iOS allows."
                        .to_owned(),
                    rank: 1,
                    protections: Some(Protections {
                        ios: Some(IosProtections {
                            screen_time_lock: true,
                            prevent_uninstall: false,
                            require_vpn: true,
                            safari_extension_required: true,
                            lock_date_time: true,
                            always_on_vpn: false,
                            restrict_account_changes: false,
                            disable_safari_private_browsing: false,
                        }),
                        network: Some(NetworkProtections {
                            require_vpn: true,
                            lock_private_dns: false,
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
    fn ios_seed_keeps_springboard_and_lockin_open() {
        let bundle = ios_startup_bundle();
        let apps = bundle.apps.expect("apps");
        for id in [
            "com.apple.springboard",
            "chrisalexanderpop.lockin.app",
            "com.apple.mobilephone",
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
        let ios = level.protections.expect("protections").ios.expect("ios");
        assert!(ios.screen_time_lock);
        assert!(ios.safari_extension_required);
        assert!(!ios.prevent_uninstall);
    }
}
