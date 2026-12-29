//! Apply an encoded policy bundle onto the live VPN session.
#![allow(clippy::needless_pass_by_value)]

use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::NetworkMode;
use lockin_proto::policy::v1::EvalContext;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::{CoreError, decode_error};

use super::{
    HostRules, accountability_paused, bundle_sink, host_rules_at, namida_host_allow,
    store_namida_allow, wall_now_unix_ms,
};

/// Replaces rule-derived DNS names from an encoded `PolicyBundle`.
///
/// Tunnels, counters, manual blocks, and an imported upstream stay. A sink
/// address on the bundle's network policy is copied onto the session. An
/// empty sink leaves the session sink alone. When the bundle has a network
/// policy, its `exceptions` list replaces the session list, `strip_ech` is
/// copied, and DNS-only or full VPN replaces the session mode. Unspecified
/// mode leaves the mode from `net_open`. A bundle with no network policy
/// leaves that list alone. The active commitment level's network protections
/// replace the session's, and a missing, `off`, or unknown level resets them.
/// Resolver forwarders and a positive TTL cap are copied when present. An
/// active commitment level of `off` clears
/// rule-derived host names, site lists, and rule uids. A later bundle whose
/// level is above off installs the names again. Uid blocks come back when the
/// caller pushes `net_app_block_packages`, which is empty while the level is
/// off. Unsupported-browser DNS sinks and their packet blocks stay stored and
/// do not enforce until the level is above off. Tunnels, manual blocks, and
/// the selected profile stay.
///
/// # Errors
///
/// [`CoreError::Decode`] when `bundle` is not a `PolicyBundle`.
/// `not_open` when `net_open` has not run.
#[uniffi::export]
pub fn net_apply_bundle(bundle: Vec<u8>) -> Result<(), CoreError> {
    let ctx = EvalContext {
        now_unix_ms: wall_now_unix_ms(),
        ..EvalContext::default()
    };
    net_apply_bundle_at(&bundle, &ctx)
}

/// Like [`net_apply_bundle`], decoding an encoded `EvalContext` (signals, local timezone offset,
/// grants, usage, platform, trusted time) so signal- and schedule-gated rules evaluate
/// identically in the VPN and foreground enforcer.
///
/// # Errors
///
/// [`CoreError::Decode`] when `bundle` or `context` cannot be decoded, or `not_open`.
#[uniffi::export]
pub fn net_apply_bundle_with_context(bundle: Vec<u8>, context: Vec<u8>) -> Result<(), CoreError> {
    let mut ctx = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    if ctx.now_unix_ms == 0 {
        ctx.now_unix_ms = wall_now_unix_ms();
    }
    net_apply_bundle_at(&bundle, &ctx)
}

/// Like [`net_apply_bundle`], using an explicit [`EvalContext`] (local `utc_offset_minutes`,
/// `device_id`, `platform`, `trusted_unix_ms`, and active `grants`) so schedule-gated and
/// platform-scoped rules evaluate identically on Linux and Android.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `bundle` is not a `PolicyBundle`, or `not_open`.
pub fn net_apply_bundle_at(bundle: &[u8], ctx: &EvalContext) -> Result<(), CoreError> {
    let bundle =
        PolicyBundle::decode(bundle).map_err(|error| decode_error("PolicyBundle", &error))?;
    let paused = accountability_paused(&bundle);
    let rules = if paused {
        HostRules {
            blocks: Vec::new(),
            exceptions: Vec::new(),
            blocked_services: Vec::new(),
        }
    } else {
        host_rules_at(&bundle, ctx)
    };
    let lists = if paused {
        Vec::new()
    } else {
        let mut lists = crate::lists::blocking_named_indexes(&bundle, ctx);
        if !rules.blocked_services.is_empty()
            && let Some(dir) = crate::lists::noted_dir()
        {
            for (id, index) in
                crate::alt_frontends::active_alt_indexes(&dir, &rules.blocked_services)
            {
                lists.push((id, index, rules.exceptions.clone()));
            }
        }
        for (_, _, skip) in &mut lists {
            skip.extend(
                crate::lists::skipped_hosts()
                    .iter()
                    .copied()
                    .map(str::to_owned),
            );
        }
        lists
    };
    let allowed_hosts: Vec<(String, String)> = bundle
        .network
        .as_ref()
        .map(|network| {
            network
                .allowed_hosts
                .iter()
                .map(|entry| (entry.host.clone(), entry.app_id.clone()))
                .collect()
        })
        .unwrap_or_default();
    let sink = bundle_sink(&bundle).map(str::to_owned);
    let protections = active_network_protections(&bundle);
    let namida_allow = if paused {
        None
    } else {
        namida_host_allow(&bundle)
    };
    crate::net::with_live(|session, _scratch| {
        session.set_accountability_paused(paused);
        session.replace_rule_names(&rules.blocks, &rules.exceptions);
        session.install_named_lists(lists);
        session.set_allowed_hosts(&allowed_hosts);
        store_namida_allow(session, namida_allow.as_ref());
        if let Some(p) = protections {
            session.set_protections(p);
        }
        if paused {
            session.set_rule_uids(&[]);
        }
        if let Some(address) = sink.as_deref() {
            session.set_sinkhole(address);
        }
        if let Some(network) = bundle.network.as_ref() {
            let mut policy = session.policy().clone();
            policy.exceptions.clone_from(&network.exceptions);
            policy.strip_ech = network.strip_ech;
            if matches!(network.mode(), NetworkMode::DnsOnly | NetworkMode::FullVpn) {
                policy.mode = network.mode;
            }
            if let Some(resolver) = network.resolver.as_ref() {
                let target = policy.resolver.get_or_insert_with(Default::default);
                if !resolver.forwarders.is_empty() {
                    target.forwarders.clone_from(&resolver.forwarders);
                }
                if resolver.max_ttl_seconds > 0 {
                    target.max_ttl_seconds = resolver.max_ttl_seconds;
                }
            }
            session.set_policy(policy);
        }
        Ok(())
    })
}

fn active_network_protections(bundle: &PolicyBundle) -> Option<NetworkProtections> {
    let commitment = bundle.commitment.as_ref()?;
    let active = commitment.active_level_id.as_str();
    if active.is_empty() || active == crate::startup::OFF_LEVEL_ID {
        return Some(NetworkProtections::default());
    }
    let protections = commitment
        .levels
        .iter()
        .find(|level| level.id == active)
        .and_then(|level| level.protections.as_ref())
        .and_then(|protections| protections.network)
        .unwrap_or_default();
    Some(protections)
}
