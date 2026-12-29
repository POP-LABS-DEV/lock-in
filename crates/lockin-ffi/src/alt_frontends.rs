//! Runtime-synced alternative-frontend registries (`libredirect` + `farside`),
//! merged per parent service into `site-lists/alt-<service_id>.idx`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use lockin_netcore::{HostIndex, encode_hosts};
use lockin_proto::browser::v1::{PolicyPush, ServiceHostGroup};
use lockin_proto::policy::v1::{Flow, response_step};
use lockin_proto::sync::v1::PolicyBundle;
use lockin_runtime::alt_frontends::{
    normalize_public_dns_host, parse_farside_json, parse_libredirect_json,
};
use lockin_runtime::services::ServiceCatalog;
use prost::Message;

use crate::{CoreError, decode_error};

const MAX_BODY: u64 = 32 * 1024 * 1024;
const META_REDIRECTORS: &[&str] = &["farside.link"];

pub const SOURCES: &[(&str, &str)] = &[
    (
        "libredirect",
        "https://raw.githubusercontent.com/libredirect/instances/main/data.json",
    ),
    (
        "farside",
        "https://raw.githubusercontent.com/benbusby/farside/main/services-full.json",
    ),
];

/// One alt-frontend registry source the daemon/enforcer fetches over HTTPS.
#[derive(uniffi::Record)]
pub struct AltFrontendSource {
    pub id: String,
    pub url: String,
}

/// Every alt-frontend registry source in fetch order.
#[uniffi::export]
#[must_use]
pub fn alt_frontend_sources() -> Vec<AltFrontendSource> {
    SOURCES
        .iter()
        .map(|(id, url)| AltFrontendSource {
            id: (*id).to_owned(),
            url: (*url).to_owned(),
        })
        .collect()
}

/// Returns true when any enabled blocking flow selects a whole-host domain for a service
/// that has alt-frontend registries.
///
/// # Errors
/// Returns [`CoreError::Decode`] when `bundle` is not a valid `PolicyBundle`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn bundle_needs_alt_frontends(bundle: Vec<u8>) -> Result<bool, CoreError> {
    let parsed = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    Ok(bundle_needs_alt_frontends_ref(&parsed))
}

#[must_use]
pub fn bundle_needs_alt_frontends_ref(bundle: &PolicyBundle) -> bool {
    let catalog = ServiceCatalog::global();
    bundle.flows.iter().any(|flow| {
        flow_could_block(flow)
            && flow.selects.iter().any(|sel| {
                sel.extension_id == "lockin.builtin.web"
                    && sel.kind == "host"
                    && !crate::lists::has_path_scope(sel)
                    && catalog
                        .find_by_web_or_media_host(&sel.key)
                        .is_some_and(|entry| {
                            !entry.libredirect_keys.is_empty() || !entry.farside_types.is_empty()
                        })
            })
    })
}

/// Parses `site-lists/alt-src-<source_id>.body.tmp`, stores per-service host indexes, and
/// rebuilds `site-lists/alt-<service_id>.idx` + `site-lists/alt-meta.idx`.
///
/// On non-empty `error`, preserves existing indexes and records `alt-src-<source_id>.err`.
///
/// # Errors
/// Returns [`CoreError::Store`] if `source_id` is unknown or writing an index fails.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_alt_frontends(
    files_dir: String,
    source_id: String,
    error: String,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let _ = now_unix_ms;
    if !SOURCES.iter().any(|(id, _)| *id == source_id) {
        return Err(store_err("bad_alt_source"));
    }
    let dir = Path::new(&files_dir);
    crate::lists::note_site_list_dir(files_dir.clone());
    let body_path = crate::lists::list_path(dir, &format!("alt-src-{source_id}.body.tmp"));

    if !error.is_empty() {
        let _ = std::fs::remove_file(&body_path);
        write_note(dir, &format!("alt-src-{source_id}.err"), error.as_bytes());
        return Ok(());
    }

    let parsed = read_and_parse(dir, &source_id, &body_path);
    let _ = std::fs::remove_file(&body_path);
    let by_service = match parsed {
        Ok(map) => map,
        Err(reason) => {
            write_note(dir, &format!("alt-src-{source_id}.err"), reason.as_bytes());
            return Ok(());
        }
    };

    let catalog = ServiceCatalog::global();
    for entry in &catalog.services {
        let idx_name = format!("alt-src-{source_id}-{}.idx", entry.id);
        let hosts = by_service.get(&entry.id).cloned().unwrap_or_default();
        if hosts.is_empty() {
            let _ = std::fs::remove_file(crate::lists::list_path(dir, &idx_name));
        } else {
            write_idx(dir, &idx_name, &hosts)?;
        }
    }

    rebuild_merged_indexes(dir, catalog)?;
    let _ = std::fs::remove_file(crate::lists::list_path(
        dir,
        &format!("alt-src-{source_id}.err"),
    ));
    write_note(dir, "alt-frontends.ok", b"ok");
    Ok(())
}

/// Encoded `PolicyPush` containing populated `service_hosts` for browser extensions.
///
/// # Errors
/// Returns [`CoreError::Decode`] if `bundle` is not a valid `PolicyBundle`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn service_host_groups(files_dir: String, bundle: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let parsed = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let groups = policy_push_service_hosts(Path::new(&files_dir), &parsed);
    Ok(PolicyPush {
        service_hosts: groups,
        ..PolicyPush::default()
    }
    .encode_to_vec())
}

/// Builds `ServiceHostGroup` entries for all services with alt-frontends or media hosts.
#[must_use]
pub fn policy_push_service_hosts(dir: &Path, bundle: &PolicyBundle) -> Vec<ServiceHostGroup> {
    let _ = bundle;
    let catalog = ServiceCatalog::global();
    let mut out = Vec::new();
    for entry in &catalog.services {
        if entry.libredirect_keys.is_empty()
            && entry.farside_types.is_empty()
            && entry.media_hosts.is_empty()
        {
            continue;
        }
        let mut aliases = BTreeSet::new();
        for host in &entry.media_hosts {
            aliases.insert(host.clone());
        }
        if let Some(idx) = HostIndex::map(&crate::lists::list_path(
            dir,
            &format!("alt-{}.idx", entry.id),
        )) {
            aliases.extend(idx.host_list());
        }
        for host in crate::domain_profiles::latched_hosts_for_service(dir, &entry.id) {
            aliases.insert(host);
        }
        if !entry.libredirect_keys.is_empty() || !entry.farside_types.is_empty() {
            for meta in META_REDIRECTORS {
                aliases.insert((*meta).to_owned());
            }
        }
        if aliases.is_empty() && entry.web_hosts.len() <= 1 {
            continue;
        }
        out.push(ServiceHostGroup {
            service_id: entry.id.clone(),
            canonical_hosts: entry.web_hosts.clone(),
            alias_hosts: aliases.into_iter().collect(),
        });
    }
    out
}

/// Resolves an alt-frontend or latched host to its parent `service_id`, if known.
#[must_use]
pub(crate) fn service_id_for_alt_host(dir: &Path, host: &str) -> Option<String> {
    let normalized = normalize_public_dns_host(host)?;
    if crate::lists::skipped(&normalized) {
        return None;
    }
    if let Some(service_id) = crate::domain_profiles::latched_service_for_host(dir, &normalized) {
        return Some(service_id);
    }
    for entry in &ServiceCatalog::global().services {
        let path = crate::lists::list_path(dir, &format!("alt-{}.idx", entry.id));
        if HostIndex::map(&path).is_some_and(|idx| idx.contains(&normalized)) {
            return Some(entry.id.clone());
        }
    }
    None
}

/// Returns true when `host` is a known meta-redirector (e.g. `farside.link`).
#[must_use]
pub(crate) fn is_meta_redirector_host(dir: &Path, host: &str) -> bool {
    let Some(normalized) = normalize_public_dns_host(host) else {
        return false;
    };
    if META_REDIRECTORS
        .iter()
        .any(|meta| normalized == *meta || normalized.ends_with(&format!(".{meta}")))
    {
        return true;
    }
    HostIndex::map(&crate::lists::list_path(dir, "alt-meta.idx"))
        .is_some_and(|idx| idx.contains(&normalized))
}

/// Returns active alt-frontend `HostIndex`es (synced + latched `domain-profiles.pb` + meta-redirectors)
/// for every service in `blocked_services`.
#[must_use]
pub(crate) fn active_alt_indexes(
    dir: &Path,
    blocked_services: &[String],
) -> Vec<(String, HostIndex)> {
    if blocked_services.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut latched = BTreeSet::new();

    for service_id in blocked_services {
        let idx_path = crate::lists::list_path(dir, &format!("alt-{service_id}.idx"));
        if let Some(idx) = HostIndex::map(&idx_path) {
            out.push((format!("alt-{service_id}"), idx));
        }
        for host in crate::domain_profiles::latched_hosts_for_service(dir, service_id) {
            if !crate::lists::skipped(&host) {
                latched.insert(host);
            }
        }
    }

    if !latched.is_empty() {
        let list: Vec<String> = latched.into_iter().collect();
        if let Some(idx) = HostIndex::from_bytes(encode_hosts(&list)) {
            out.push(("alt-latched".to_owned(), idx));
        }
    }

    let meta_path = crate::lists::list_path(dir, "alt-meta.idx");
    if let Some(idx) = HostIndex::map(&meta_path) {
        out.push(("alt-meta".to_owned(), idx));
    } else {
        let fallback: Vec<String> = META_REDIRECTORS.iter().map(|s| (*s).to_owned()).collect();
        if let Some(idx) = HostIndex::from_bytes(encode_hosts(&fallback)) {
            out.push(("alt-meta".to_owned(), idx));
        }
    }

    out
}

fn read_and_parse(
    _dir: &Path,
    source_id: &str,
    body_path: &Path,
) -> Result<BTreeMap<String, Vec<String>>, &'static str> {
    let meta = std::fs::metadata(body_path).map_err(|_| "missing_body")?;
    if meta.len() > MAX_BODY {
        return Err("too_large");
    }
    let bytes = std::fs::read(body_path).map_err(|_| "missing_body")?;
    if bytes.len() as u64 > MAX_BODY {
        return Err("too_large");
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "bad_body")?;
    let catalog = ServiceCatalog::global();
    let mut map = match source_id {
        "libredirect" => parse_libredirect_json(catalog, text).map_err(|_| "bad_json")?,
        "farside" => parse_farside_json(catalog, text).map_err(|_| "bad_json")?,
        _ => return Err("bad_alt_source"),
    };
    for hosts in map.values_mut() {
        hosts.retain(|h| !crate::lists::skipped(h));
    }
    map.retain(|_, hosts| !hosts.is_empty());
    if map.is_empty() {
        return Err("empty");
    }
    Ok(map)
}

fn rebuild_merged_indexes(dir: &Path, catalog: &ServiceCatalog) -> Result<(), CoreError> {
    for entry in &catalog.services {
        let mut merged = BTreeSet::new();
        for (source_id, _) in SOURCES {
            let src_path =
                crate::lists::list_path(dir, &format!("alt-src-{source_id}-{}.idx", entry.id));
            if let Some(idx) = HostIndex::map(&src_path) {
                for host in idx.host_list() {
                    if !crate::lists::skipped(&host) {
                        merged.insert(host);
                    }
                }
            }
        }
        let target_name = format!("alt-{}.idx", entry.id);
        if merged.is_empty() {
            let _ = std::fs::remove_file(crate::lists::list_path(dir, &target_name));
        } else {
            let list: Vec<String> = merged.into_iter().collect();
            write_idx(dir, &target_name, &list)?;
        }
    }
    let meta: Vec<String> = META_REDIRECTORS.iter().map(|s| (*s).to_owned()).collect();
    write_idx(dir, "alt-meta.idx", &meta)
}

fn write_idx(dir: &Path, name: &str, hosts: &[String]) -> Result<(), CoreError> {
    let path = crate::lists::list_path(dir, name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| store_err("write_index"))?;
    }
    let tmp = crate::lists::list_path(dir, &format!("{name}.tmp"));
    std::fs::write(&tmp, encode_hosts(hosts)).map_err(|_| store_err("write_index"))?;
    std::fs::rename(tmp, path).map_err(|_| store_err("write_index"))
}

fn write_note(dir: &Path, name: &str, bytes: &[u8]) {
    let path = crate::lists::list_path(dir, name);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

fn flow_could_block(flow: &Flow) -> bool {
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
        .any(|step| matches!(step.action, Some(response_step::Action::Block(_))))
}

fn store_err(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lockin-alt-frontends-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("site-lists")).expect("mkdir");
        dir
    }

    #[test]
    fn merges_libredirect_and_farside_and_preserves_index_on_error() {
        let dir = temp_dir("merge");
        let dir_str = dir.to_string_lossy().into_owned();

        let lr_body = r#"{
            "invidious": {"clearnet": ["https://inv.nadeko.net", "https://github.com/iv-org/invidious"]},
            "redlib": {"clearnet": ["https://redlib.catsarch.com"]}
        }"#;
        std::fs::write(dir.join("site-lists/alt-src-libredirect.body.tmp"), lr_body)
            .expect("write");
        sync_alt_frontends(
            dir_str.clone(),
            "libredirect".to_owned(),
            String::new(),
            1000,
        )
        .expect("sync libredirect");

        let fs_body = r#"[
            {"type": "piped", "fallback": "https://piped.video", "instances": ["https://piped.kavin.rocks"]}
        ]"#;
        std::fs::write(dir.join("site-lists/alt-src-farside.body.tmp"), fs_body).expect("write");
        sync_alt_frontends(dir_str.clone(), "farside".to_owned(), String::new(), 2000)
            .expect("sync farside");

        assert_eq!(
            service_id_for_alt_host(&dir, "inv.nadeko.net").as_deref(),
            Some("youtube")
        );
        assert_eq!(
            service_id_for_alt_host(&dir, "piped.video").as_deref(),
            Some("youtube")
        );
        assert_eq!(
            service_id_for_alt_host(&dir, "redlib.catsarch.com").as_deref(),
            Some("reddit")
        );
        assert!(service_id_for_alt_host(&dir, "github.com").is_none());
        assert!(is_meta_redirector_host(&dir, "farside.link"));

        // Failed follow-up sync preserves existing index.
        sync_alt_frontends(
            dir_str,
            "libredirect".to_owned(),
            "http_503".to_owned(),
            3000,
        )
        .expect("sync error keeps prior");
        assert_eq!(
            service_id_for_alt_host(&dir, "inv.nadeko.net").as_deref(),
            Some("youtube")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn policy_push_groups_include_synced_and_latched_hosts() {
        let dir = temp_dir("groups");
        let dir_str = dir.to_string_lossy().into_owned();
        let lr_body = r#"{"invidious": {"clearnet": ["https://inv.nadeko.net"]}}"#;
        std::fs::write(dir.join("site-lists/alt-src-libredirect.body.tmp"), lr_body)
            .expect("write");
        sync_alt_frontends(
            dir_str.clone(),
            "libredirect".to_owned(),
            String::new(),
            1000,
        )
        .expect("sync");
        crate::domain_profiles::record_frontend_detection(
            dir_str.clone(),
            "my-private-inv.example.org".to_owned(),
            "youtube".to_owned(),
            "invidious".to_owned(),
            2000,
        )
        .expect("latch");

        let bytes =
            service_host_groups(dir_str, PolicyBundle::default().encode_to_vec()).expect("groups");
        let push = PolicyPush::decode(bytes.as_slice()).expect("decode");
        let yt = push
            .service_hosts
            .iter()
            .find(|g| g.service_id == "youtube")
            .expect("youtube group");
        assert!(yt.canonical_hosts.iter().any(|h| h == "youtube.com"));
        assert!(yt.alias_hosts.iter().any(|h| h == "inv.nadeko.net"));
        assert!(
            yt.alias_hosts
                .iter()
                .any(|h| h == "my-private-inv.example.org")
        );
        assert!(yt.alias_hosts.iter().any(|h| h == "googlevideo.com"));
        assert!(yt.alias_hosts.iter().any(|h| h == "farside.link"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
