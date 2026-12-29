//! Host selectors on block flows become the DNS block list.
#![allow(clippy::needless_pass_by_value)]

use std::time::{SystemTime, UNIX_EPOCH};

use lockin_policy::CompiledBundle;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Flow, HitSource, SelectMode, SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

const HOST_KIND: &str = "host";
pub(super) const APPS_EXTENSION: &str = "lockin.builtin.apps";
pub(super) const APP_KIND: &str = "app";
pub(super) const NAMIDA_EXTENSION: &str = "lock-in.extension.com.msob7y.namida";
pub(crate) const NAMIDA_PACKAGE: &str = "com.msob7y.namida";
/// Linux socket attribution uses the executable name, not the phone package id.
const NAMIDA_LINUX_ID: &str = "namida";
/// `YouTube` names Namida may use. Covers every `youtube` service web/media host plus
/// the player attestation host so playback and channel thumbnails work while `YouTube`
/// stays blocked in all other apps.
const NAMIDA_ALLOW_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "googlevideo.com",
    "youtubei.googleapis.com",
    "youtube.googleapis.com",
    "jnn-pa.googleapis.com",
    "ytimg.com",
    "yt3.ggpht.com",
];

/// Host names a bundle should sink, host names those flows except, and matched service IDs.
pub struct HostRules {
    pub blocks: Vec<String>,
    pub exceptions: Vec<String>,
    pub blocked_services: Vec<String>,
}

/// Enabled block flows contribute their `host` select keys.
/// App selectors stay app blocks. Host exceptions on those flows are not blocked.
#[must_use]
#[allow(dead_code)]
pub fn host_rules(bundle: &PolicyBundle) -> HostRules {
    host_rules_at(bundle, &EvalContext::default())
}

/// Like `host_rules` but evaluates flows against the given context (schedules, profiles, grants).
#[must_use]
pub fn host_rules_at(bundle: &PolicyBundle, ctx: &EvalContext) -> HostRules {
    let compiled = compile_network_rules(bundle);
    let mut blocks = Vec::new();
    let mut exceptions = Vec::new();
    let mut blocked_services = Vec::new();
    let catalog = lockin_runtime::services::ServiceCatalog::global();
    for flow in &bundle.flows {
        if !response_blocks(flow)
            || !blocks_at_dns(flow)
            || flow.select_mode() == SelectMode::AllExceptListed
        {
            continue;
        }
        let mut selectors: Vec<SelectorRef> = flow
            .selects
            .iter()
            .filter(|s| s.kind == HOST_KIND && !s.key.is_empty())
            .cloned()
            .collect();
        let mut list_hosts: Vec<String> = Vec::new();
        for s in &flow.selects {
            if s.extension_id == APPS_EXTENSION && s.kind == "app_list" && !s.key.is_empty() {
                for list in lockin_policy::app_lists_for(bundle) {
                    if list.id == s.key {
                        for host in &list.web_hosts {
                            if !list
                                .excluded_web_hosts
                                .iter()
                                .any(|ex| ex.eq_ignore_ascii_case(host))
                            {
                                push_name(&mut list_hosts, host);
                            }
                        }
                    }
                }
            }
        }
        for host in &list_hosts {
            selectors.push(SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: HOST_KIND.to_owned(),
                key: host.clone(),
                ..SelectorRef::default()
            });
        }
        let hit = SelectorHit {
            selectors,
            app_id: String::new(),
            source: i32::from(HitSource::Network),
            detections: Vec::new(),
            ..SelectorHit::default()
        };
        if hit.selectors.is_empty() {
            continue;
        }
        let event = Event {
            at_unix_ms: ctx.now_unix_ms,
            kind: Some(event::Kind::Hit(hit)),
            ..Event::default()
        };
        let verdict = compiled.evaluate(ctx, &event);
        if verdict.decision() == Decision::Block {
            for sel in &flow.selects {
                if sel.kind == HOST_KIND
                    && !sel.key.is_empty()
                    && !crate::lists::has_path_scope(sel)
                {
                    push_name(&mut blocks, &sel.key);
                    if let Some(service) = catalog.find_by_web_or_media_host(&sel.key) {
                        for net_host in
                            lockin_runtime::services::ServiceCatalog::network_hosts_for(service)
                        {
                            push_name(&mut blocks, &net_host);
                        }
                        push_name(&mut blocked_services, &service.id);
                    }
                }
            }
            for host in &list_hosts {
                push_name(&mut blocks, host);
                if let Some(service) = catalog.find_by_web_or_media_host(host) {
                    for net_host in
                        lockin_runtime::services::ServiceCatalog::network_hosts_for(service)
                    {
                        push_name(&mut blocks, &net_host);
                    }
                    push_name(&mut blocked_services, &service.id);
                }
            }
            for except in &flow.exceptions {
                if except.kind == HOST_KIND
                    && !except.key.is_empty()
                    && !crate::lists::has_path_scope(except)
                {
                    push_name(&mut exceptions, &except.key);
                }
            }
        }
    }
    blocks.retain(|name| {
        !exceptions
            .iter()
            .any(|except| except.eq_ignore_ascii_case(name))
    });
    HostRules {
        blocks,
        exceptions,
        blocked_services,
    }
}

/// Sink address on the bundle's network policy, when one is set.
#[must_use]
pub fn bundle_sink(bundle: &PolicyBundle) -> Option<&str> {
    let address = bundle
        .network
        .as_ref()?
        .resolver
        .as_ref()?
        .sinkhole_address
        .as_str();
    if address.is_empty() {
        None
    } else {
        Some(address)
    }
}

#[path = "hosts_apply.rs"]
mod apply;
#[path = "hosts_apps.rs"]
mod apps;

pub use apply::{net_apply_bundle, net_apply_bundle_at, net_apply_bundle_with_context};
pub use apps::{net_app_block_packages, net_app_block_packages_with_context};

#[cfg(test)]
pub use apps::app_block_packages;
#[cfg(test)]
use apps::block_packages_at;

pub(super) fn wall_now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(super) fn accountability_paused(bundle: &PolicyBundle) -> bool {
    bundle
        .commitment
        .as_ref()
        .is_some_and(|commitment| commitment.active_level_id == crate::startup::OFF_LEVEL_ID)
}

pub(super) fn compile_network_rules(bundle: &PolicyBundle) -> CompiledBundle {
    let mut network_bundle = bundle.clone();
    network_bundle.night_plans.clear();
    CompiledBundle::compile(network_bundle)
}

fn response_blocks(flow: &Flow) -> bool {
    if !flow.enabled {
        return false;
    }
    let Some(ladder) = flow.respond.as_ref() else {
        return true;
    };
    if ladder.steps.is_empty() {
        return true;
    }
    ladder
        .steps
        .iter()
        .rev()
        .find(|step| step.from_attempt <= 1 && step.gate.is_none())
        .is_some_and(|step| matches!(step.action, Some(response_step::Action::Block(_))))
}

/// Unset `block_at_dns` means true (legacy flows still feed VPN DNS).
fn blocks_at_dns(flow: &Flow) -> bool {
    flow.block_at_dns != Some(false)
}

/// Phone packets use [`NAMIDA_PACKAGE`]. Linux reports the binary name
/// [`NAMIDA_LINUX_ID`]. A custom install id is included too.
fn namida_network_ids(configured: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for id in [configured, NAMIDA_PACKAGE, NAMIDA_LINUX_ID] {
        let id = id.trim();
        if id.is_empty() || ids.iter().any(|have| have == id) {
            continue;
        }
        ids.push(id.to_owned());
    }
    ids
}

/// Writes the `YouTube` allow onto every id Namida can show up as, or clears them.
pub(super) fn store_namida_allow(
    session: &mut lockin_netcore::Session,
    allow: Option<&(String, Vec<String>)>,
) {
    for id in namida_network_ids("") {
        session.set_app_host_allow(&id, &[]);
    }
    let Some((app_id, hosts)) = allow else {
        return;
    };
    for id in namida_network_ids(app_id) {
        session.set_app_host_allow(&id, hosts);
    }
}

/// When the Namida companion is installed with `audio_only`, return its package and allow hosts.
pub(super) fn namida_host_allow(bundle: &PolicyBundle) -> Option<(String, Vec<String>)> {
    use lockin_proto::extension::v1::NamidaInstall;

    for row in &bundle.extensions {
        let Some(manifest) = row.manifest.as_ref() else {
            continue;
        };
        if manifest.id != NAMIDA_EXTENSION || !row.enabled {
            continue;
        }
        let install = if row.config.is_empty() {
            NamidaInstall {
                app_id: NAMIDA_PACKAGE.to_owned(),
                audio_only: true,
                delete_video_downloads: false,
                download_guard: lockin_proto::extension::v1::NamidaDownloadGuard::AudioOnly.into(),
            }
        } else {
            NamidaInstall::decode(row.config.as_slice()).ok()?
        };
        if !install.audio_only {
            return None;
        }
        let app_id = if install.app_id.is_empty() {
            NAMIDA_PACKAGE.to_owned()
        } else {
            install.app_id
        };
        let hosts = NAMIDA_ALLOW_HOSTS
            .iter()
            .map(|host| (*host).to_owned())
            .collect();
        return Some((app_id, hosts));
    }
    None
}

fn push_name(names: &mut Vec<String>, key: &str) {
    let key = key.trim().trim_matches('.');
    if key.is_empty() || names.iter().any(|seen| seen.eq_ignore_ascii_case(key)) {
        return;
    }
    names.push(key.to_owned());
}

#[cfg(test)]
#[path = "hosts_tests.rs"]
mod tests;
