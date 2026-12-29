//! Site-list sync. Downloads indexes the browser page check and VPN filter read.

use std::fs;
use std::path::Path;
use std::process::Command;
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

/// Collects every blocklist `(slug, url)` needed by the bundle.
#[must_use]
pub fn collect_needed_site_lists(bundle: &PolicyBundle) -> (Vec<(String, String)>, bool) {
    let mut blocklists = std::collections::BTreeMap::new();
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

fn is_idx_fresh(state_dir: &Path, idx_stem: &str, force: bool) -> bool {
    if force {
        return false;
    }
    let idx = state_dir.join("site-lists").join(format!("{idx_stem}.idx"));
    let Ok(meta) = fs::metadata(&idx) else {
        return false;
    };
    meta.len() > 0
        && meta
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_some_and(|age| age < MAX_INDEX_AGE)
}

fn curl_download(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if !(url.starts_with("https://")) {
        return Err(format!("refusing non-HTTPS site-list URL {url}"));
    }
    let status = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "2",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "30",
            "--max-filesize",
            "26214400",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("curl failed for {url}"))
    }
}

/// Kick a background list download.
pub fn spawn_sync_site_lists(state: DaemonState, bundle_bytes: &[u8], force: bool) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let bundle = PolicyBundle::decode(bundle_bytes).unwrap_or_default();
    let (blocklists, needs_fmhy) = collect_needed_site_lists(&bundle);
    let pending: Vec<(String, String)> = blocklists
        .into_iter()
        .filter(|(slug, _)| !is_idx_fresh(&state.paths.state_dir, slug, force))
        .collect();
    let pending_fmhy = needs_fmhy && !is_idx_fresh(&state.paths.state_dir, "fmhy", force);
    if pending.is_empty() && !pending_fmhy {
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
            for (slug, url) in pending {
                let body = list_dir.join(format!("{slug}.body.tmp"));
                let now = DaemonState::now_unix_ms();
                match curl_download(&url, &body) {
                    Ok(()) => {
                        if lockin_ffi::lists::sync_blocklist(
                            files_dir.clone(),
                            slug.clone(),
                            String::new(),
                            now,
                        )
                        .is_ok()
                        {
                            changed = true;
                        }
                    }
                    Err(err) => {
                        let _ =
                            lockin_ffi::lists::sync_blocklist(files_dir.clone(), slug, err, now);
                    }
                }
            }
            if pending_fmhy {
                for page in lockin_ffi::list_source::fmhy_pages() {
                    let body = list_dir.join(format!("fmhy-{}.body.tmp", page.page));
                    let now = DaemonState::now_unix_ms();
                    if curl_download(&page.url, &body).is_ok()
                        && lockin_ffi::lists::sync_fmhy(
                            files_dir.clone(),
                            page.page.clone(),
                            String::new(),
                            now,
                        )
                        .is_ok()
                    {
                        changed = true;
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
                platform: i32::from(Platform::Macos),
                ..EvalContext::default()
            };
            let _ = lockin_ffi::hosts::net_apply_bundle_at(&latest, &ctx);
            state.vpn.refresh_dns_block_table(&latest);
            state.browsers.broadcast_policy(&latest).await;
        }
    });
}
