//! Automatic Linux download and indexing for installed `lock-in.extension.list.*` site lists
//! (Block List Project lists like `porn`/`ads`, curated collections, and FMHY).
//!
//! Feeds `lockin_ffi::lists::sync_blocklist` / `sync_fmhy`, populating `<state_dir>/site-lists/*.idx`
//! for both browser `PageCheck` and VPN DNS/SNI blocking.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::EvalContext;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::ipc::DaemonState;

const LIST_PREFIX: &str = "lock-in.extension.list.";
const MAX_INDEX_AGE: Duration = Duration::from_hours(24);

static SITE_LIST_SYNC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Collects every blocklist `(slug, url)` and whether FMHY (`media`) is required by installed
/// extensions or enabled flows in `bundle`.
#[must_use]
pub fn collect_needed_site_lists(bundle: &PolicyBundle) -> (Vec<(String, String)>, bool) {
    let mut blocklists: BTreeMap<String, String> = BTreeMap::new();
    let mut needs_fmhy = false;

    let mut consider = |ext_id: &str| {
        if !ext_id.starts_with(LIST_PREFIX) {
            return;
        }
        let Some(slug) = lockin_ffi::list_source::slug_of(ext_id) else {
            return;
        };
        if slug == lockin_ffi::list_source::MEDIA_SLUG || slug.starts_with("media.") {
            needs_fmhy = true;
            return;
        }
        let url = lockin_ffi::list_source::site_list_url(ext_id.to_owned());
        if !url.is_empty() {
            blocklists.entry(slug.to_owned()).or_insert(url);
        }
    };

    for ext in &bundle.extensions {
        if ext.enabled
            && let Some(manifest) = ext.manifest.as_ref()
        {
            consider(&manifest.id);
        }
    }
    for flow in &bundle.flows {
        if !flow.enabled {
            continue;
        }
        for sel in &flow.selects {
            consider(&sel.extension_id);
        }
    }

    (blocklists.into_iter().collect(), needs_fmhy)
}

fn is_ok_marker_fresh(state_dir: &Path, name: &str, force: bool) -> bool {
    if force {
        return false;
    }
    let path = state_dir.join("site-lists").join(name);
    let Ok(meta) = fs::metadata(&path) else {
        return false;
    };
    meta.modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < MAX_INDEX_AGE)
}

fn is_idx_fresh(state_dir: &Path, idx_stem: &str, force: bool) -> bool {
    if force {
        return false;
    }
    let idx = state_dir.join("site-lists").join(format!("{idx_stem}.idx"));
    let Ok(meta) = fs::metadata(&idx) else {
        return false;
    };
    if meta.len() == 0 {
        return false;
    }
    meta.modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < MAX_INDEX_AGE)
}

fn curl_download(url: &str, dest: &Path) -> Result<(), String> {
    crate::download::curl_to_file(
        url,
        dest,
        crate::download::DownloadOptions {
            retries: 2,
            retry_delay: Duration::from_secs(2),
            connect_timeout_secs: 15,
            max_time_secs: 90,
        },
    )
}

/// Spawns a single-flight background sync for any missing or stale installed site lists.
pub fn spawn_sync_site_lists(state: DaemonState, bundle_bytes: &[u8], force: bool) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let bundle = PolicyBundle::decode(bundle_bytes).unwrap_or_default();
    let (blocklists, needs_fmhy) = collect_needed_site_lists(&bundle);

    let pending_lists: Vec<(String, String)> = blocklists
        .into_iter()
        .filter(|(slug, _)| !is_idx_fresh(&state.paths.state_dir, slug, force))
        .collect();
    let pending_fmhy = needs_fmhy && !is_idx_fresh(&state.paths.state_dir, "fmhy", force);
    let pending_alt_frontends = lockin_ffi::alt_frontends::bundle_needs_alt_frontends_ref(&bundle)
        && !is_ok_marker_fresh(&state.paths.state_dir, "alt-frontends.ok", force);

    if pending_lists.is_empty() && !pending_fmhy && !pending_alt_frontends {
        return;
    }
    if SITE_LIST_SYNC_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }

    handle.spawn(async move {
        let sync_state = state.clone();
        let updated = tokio::task::spawn_blocking(move || {
            let files_dir = sync_state.files_dir();
            let list_dir = sync_state.paths.state_dir.join("site-lists");
            lockin_ffi::lists::note_site_list_dir(files_dir.clone());
            let mut changed = false;

            for (slug, url) in pending_lists {
                let body = list_dir.join(format!("{slug}.body.tmp"));
                let now = DaemonState::now_unix_ms();
                match curl_download(&url, &body) {
                    Ok(()) => {
                        match lockin_ffi::lists::sync_blocklist(
                            files_dir.clone(),
                            slug.clone(),
                            String::new(),
                            now,
                        ) {
                            Ok(_) => {
                                let idx_bytes = fs::metadata(list_dir.join(format!("{slug}.idx")))
                                    .map_or(0, |m| m.len());
                                tracing::info!(
                                    slug = %slug,
                                    idx_bytes,
                                    "synced site list index"
                                );
                                changed = true;
                            }
                            Err(err) => {
                                tracing::warn!(slug = %slug, %err, "failed to index site list");
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(slug = %slug, %err, "failed to download site list");
                        let _ = lockin_ffi::lists::sync_blocklist(files_dir.clone(), slug, err, now);
                    }
                }
            }

            if pending_fmhy {
                for page in lockin_ffi::list_source::fmhy_pages() {
                    let body = list_dir.join(format!("fmhy-{}.body.tmp", page.page));
                    let now = DaemonState::now_unix_ms();
                    match curl_download(&page.url, &body) {
                        Ok(()) => {
                            if let Err(err) = lockin_ffi::lists::sync_fmhy(
                                files_dir.clone(),
                                page.page.clone(),
                                String::new(),
                                now,
                            ) {
                                tracing::warn!(page = %page.page, %err, "failed to index FMHY page");
                            } else {
                                tracing::info!(page = %page.page, "synced FMHY site list index");
                                changed = true;
                            }
                        }
                        Err(err) => {
                            tracing::warn!(page = %page.page, %err, "failed to download FMHY page");
                            let _ = lockin_ffi::lists::sync_fmhy(
                                files_dir.clone(),
                                page.page,
                                err,
                                now,
                            );
                        }
                    }
                }
            }

            if pending_alt_frontends {
                for src in lockin_ffi::alt_frontends::alt_frontend_sources() {
                    let body = list_dir.join(format!("alt-src-{}.body.tmp", src.id));
                    let now = DaemonState::now_unix_ms();
                    match curl_download(&src.url, &body) {
                        Ok(()) => {
                            if let Err(err) = lockin_ffi::alt_frontends::sync_alt_frontends(
                                files_dir.clone(),
                                src.id.clone(),
                                String::new(),
                                now,
                            ) {
                                tracing::warn!(source = %src.id, %err, "failed to index alt-frontends");
                            } else {
                                tracing::info!(source = %src.id, "synced alt-frontends index");
                                changed = true;
                            }
                        }
                        Err(err) => {
                            tracing::warn!(source = %src.id, %err, "failed to download alt-frontends");
                            let _ = lockin_ffi::alt_frontends::sync_alt_frontends(
                                files_dir.clone(),
                                src.id,
                                err,
                                now,
                            );
                        }
                    }
                }
            }
            changed
        })
        .await
        .unwrap_or(false);

        SITE_LIST_SYNC_IN_FLIGHT.store(false, Ordering::SeqCst);

        if updated {
            let latest = state.read_bundle_bytes();
            let now = DaemonState::now_unix_ms();
            let ctx = EvalContext {
                now_unix_ms: now,
                trusted_unix_ms: state.trusted_unix_ms(now),
                utc_offset_minutes: DaemonState::local_utc_offset_minutes(),
                device_id: state.device_id.clone(),
                platform: i32::from(Platform::Linux),
                ..EvalContext::default()
            };
            let _ = lockin_ffi::hosts::net_apply_bundle_at(&latest, &ctx);
            state.vpn.refresh_dns_block_table(&latest);
            state.browsers.broadcast_policy(&latest).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension, SelectorRef};
    use lockin_proto::policy::v1::Flow;

    #[test]
    fn collects_installed_and_flow_referenced_site_lists() {
        let bundle = PolicyBundle {
            extensions: vec![InstalledExtension {
                manifest: Some(ExtensionManifest {
                    id: "lock-in.extension.list.porn".to_owned(),
                    ..ExtensionManifest::default()
                }),
                enabled: true,
                ..InstalledExtension::default()
            }],
            flows: vec![Flow {
                id: "f1".to_owned(),
                enabled: true,
                selects: vec![
                    SelectorRef {
                        extension_id: "lock-in.extension.list.porn".to_owned(),
                        kind: "list".to_owned(),
                        key: "porn".to_owned(),
                        ..SelectorRef::default()
                    },
                    SelectorRef {
                        extension_id: "lock-in.extension.list.media".to_owned(),
                        kind: "list".to_owned(),
                        key: "media".to_owned(),
                        ..SelectorRef::default()
                    },
                ],
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };

        let (lists, needs_fmhy) = collect_needed_site_lists(&bundle);
        assert!(needs_fmhy);
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].0, "porn");
        assert!(lists[0].1.contains("porn"));
    }
}
