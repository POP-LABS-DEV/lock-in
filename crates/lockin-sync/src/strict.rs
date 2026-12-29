//! When two copies have no edit time, keep every block that is on.
//!
//! A later edit time still replaces the whole item. This only fills the gap
//! where the clocks cannot be compared, so a higher counter cannot turn a
//! shield off.

use std::collections::BTreeMap;

use lockin_proto::commitment::v1::{
    AndroidProtections, CommitmentLevel, IosProtections, LinuxProtections, MacProtections,
    NetworkProtections, Protections, SensorFailure, SourceRoot,
};

/// Fold `extra`'s blocks into `base`. A flag that is on stays on. A longer
/// wait stays. An allow-list shrinks to the overlap, and an empty allow-list
/// stays empty because that means only Lock-In is permitted.
pub fn tighten_level(base: &mut CommitmentLevel, extra: &CommitmentLevel) {
    base.lower_delay_minutes = base.lower_delay_minutes.max(extra.lower_delay_minutes);
    base.decommission_delay_minutes = base
        .decommission_delay_minutes
        .max(extra.decommission_delay_minutes);
    if base.decommission_unlock.is_none() {
        base.decommission_unlock
            .clone_from(&extra.decommission_unlock);
    } else if let (Some(base_unlock), Some(extra_unlock)) = (
        base.decommission_unlock.as_mut(),
        extra.decommission_unlock.as_ref(),
    ) && base_unlock.paths.is_empty()
        && base_unlock.routes.is_empty()
        && (!extra_unlock.paths.is_empty() || !extra_unlock.routes.is_empty())
    {
        *base_unlock = extra_unlock.clone();
    }
    let Some(extra) = extra.protections.as_ref() else {
        return;
    };
    let protections = base.protections.get_or_insert_with(Protections::default);
    tighten_protections(protections, extra);
}

fn tighten_protections(base: &mut Protections, extra: &Protections) {
    base.protect_app_overwrite |= extra.protect_app_overwrite;
    if let Some(extra) = extra.android.as_ref() {
        let android = base.android.get_or_insert_with(AndroidProtections::default);
        tighten_android(android, extra);
    }
    if let Some(extra) = extra.linux.as_ref() {
        let linux = base.linux.get_or_insert_with(LinuxProtections::default);
        tighten_linux(linux, extra);
    }
    if let Some(extra) = extra.macos.as_ref() {
        let macos = base.macos.get_or_insert_with(MacProtections::default);
        tighten_macos(macos, extra);
    }
    if let Some(extra) = extra.ios.as_ref() {
        let ios = base.ios.get_or_insert_with(IosProtections::default);
        tighten_ios(ios, *extra);
    }
    if let Some(extra) = extra.network.as_ref() {
        let network = base.network.get_or_insert_with(NetworkProtections::default);
        tighten_network(network, *extra);
    }
    tighten_failures(&mut base.failures, &extra.failures);
}

fn tighten_android(base: &mut AndroidProtections, extra: &AndroidProtections) {
    base.prevent_uninstall |= extra.prevent_uninstall;
    base.guard_settings |= extra.guard_settings;
    base.lock_adb |= extra.lock_adb;
    base.block_permission_removal |= extra.block_permission_removal;
    base.freeze_installs |= extra.freeze_installs;
    base.block_safe_boot |= extra.block_safe_boot;
    base.block_factory_reset |= extra.block_factory_reset;
    base.block_add_user |= extra.block_add_user;
    base.lock_date_time |= extra.lock_date_time;
    base.block_split_screen |= extra.block_split_screen;
    base.block_user_control |= extra.block_user_control;
    base.block_work_profile |= extra.block_work_profile;
    base.block_clone_profile |= extra.block_clone_profile;
    base.block_private_space |= extra.block_private_space;
    base.block_user_credentials |= extra.block_user_credentials;
    base.block_usb_file_transfer |= extra.block_usb_file_transfer;
    base.disable_backup_service |= extra.disable_backup_service;
    base.disable_trust_agents |= extra.disable_trust_agents;
    base.hidden_app_ids = union_ids(&base.hidden_app_ids, &extra.hidden_app_ids);
    base.uninstall_protected_app_ids = union_ids(
        &base.uninstall_protected_app_ids,
        &extra.uninstall_protected_app_ids,
    );
    base.permitted_accessibility_services = tighter_allow(
        &base.permitted_accessibility_services,
        &extra.permitted_accessibility_services,
    );
    base.permitted_input_methods = tighter_allow(
        &base.permitted_input_methods,
        &extra.permitted_input_methods,
    );
}

fn tighten_ios(base: &mut IosProtections, extra: IosProtections) {
    base.screen_time_lock |= extra.screen_time_lock;
    base.prevent_uninstall |= extra.prevent_uninstall;
    base.require_vpn |= extra.require_vpn;
    base.safari_extension_required |= extra.safari_extension_required;
    base.lock_date_time |= extra.lock_date_time;
    base.always_on_vpn |= extra.always_on_vpn;
    base.restrict_account_changes |= extra.restrict_account_changes;
    base.disable_safari_private_browsing |= extra.disable_safari_private_browsing;
}

fn tighten_linux(base: &mut LinuxProtections, extra: &LinuxProtections) {
    base.protect_daemon_lifecycle |= extra.protect_daemon_lifecycle;
    base.block_unregistered_browsers |= extra.block_unregistered_browsers;
    base.freeze_policy_files |= extra.freeze_policy_files;
    base.lock_date_time |= extra.lock_date_time;
    base.block_torrent_apps |= extra.block_torrent_apps;
    base.enforce_managed_browser_policies |= extra.enforce_managed_browser_policies;
    base.block_doh_dot |= extra.block_doh_dot;
    base.source_roots = union_roots(&base.source_roots, &extra.source_roots);
}

fn tighten_macos(base: &mut MacProtections, extra: &MacProtections) {
    base.protect_daemon_lifecycle |= extra.protect_daemon_lifecycle;
    base.block_unregistered_browsers |= extra.block_unregistered_browsers;
    base.freeze_policy_files |= extra.freeze_policy_files;
    base.lock_date_time |= extra.lock_date_time;
    base.enforce_managed_browser_policies |= extra.enforce_managed_browser_policies;
    base.block_doh_dot |= extra.block_doh_dot;
    base.require_accessibility |= extra.require_accessibility;
    base.require_screen_recording |= extra.require_screen_recording;
    base.source_roots = union_roots(&base.source_roots, &extra.source_roots);
}

fn tighten_network(base: &mut NetworkProtections, extra: NetworkProtections) {
    base.require_vpn |= extra.require_vpn;
    base.lock_private_dns |= extra.lock_private_dns;
    base.guard_upstreams |= extra.guard_upstreams;
    base.fallback_requires_full_vpn |= extra.fallback_requires_full_vpn;
    base.block_browser_vpn_extensions |= extra.block_browser_vpn_extensions;
}

fn tighten_failures(base: &mut Vec<SensorFailure>, extra: &[SensorFailure]) {
    for failure in extra {
        if let Some(kept) = base.iter_mut().find(|item| item.sensor == failure.sensor) {
            if failure.mode > kept.mode {
                kept.mode = failure.mode;
            }
            kept.grace_seconds = kept.grace_seconds.min(failure.grace_seconds);
        } else {
            base.push(*failure);
        }
    }
}

fn union_ids(left: &[String], right: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = left.iter().chain(right.iter()).cloned().collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Empty means only Lock-In is allowed, which blocks more than a list of extras.
fn tighter_allow(left: &[String], right: &[String]) -> Vec<String> {
    if left.is_empty() || right.is_empty() {
        return Vec::new();
    }
    let right: std::collections::BTreeSet<&str> = right.iter().map(String::as_str).collect();
    let mut ids: Vec<String> = left
        .iter()
        .filter(|id| right.contains(id.as_str()))
        .cloned()
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn union_roots(left: &[SourceRoot], right: &[SourceRoot]) -> Vec<SourceRoot> {
    let mut roots: BTreeMap<String, SourceRoot> = BTreeMap::new();
    for root in left.iter().chain(right.iter()) {
        roots
            .entry(root.path.clone())
            .and_modify(|kept| kept.include_git |= root.include_git)
            .or_insert_with(|| root.clone());
    }
    roots.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_browser_vpn_block_stays_on() {
        let mut base = CommitmentLevel {
            protections: Some(Protections {
                network: Some(NetworkProtections::default()),
                ..Protections::default()
            }),
            ..CommitmentLevel::default()
        };
        let extra = CommitmentLevel {
            protections: Some(Protections {
                network: Some(NetworkProtections {
                    block_browser_vpn_extensions: true,
                    ..NetworkProtections::default()
                }),
                ..Protections::default()
            }),
            ..CommitmentLevel::default()
        };
        tighten_level(&mut base, &extra);
        assert!(
            base.protections
                .as_ref()
                .and_then(|protections| protections.network)
                .is_some_and(|network| network.block_browser_vpn_extensions)
        );
    }
}
