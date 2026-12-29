//! `UniFFI` surface for the Android enforcer and the Linux daemon.
//! Messages cross as protobuf bytes so the FFI never grows a second copy of the schema.
#![allow(unsafe_code)]
#![allow(
    clippy::similar_names,
    clippy::match_same_arms,
    clippy::needless_update,
    clippy::map_unwrap_or,
    clippy::cast_possible_truncation,
    clippy::unnecessary_wraps,
    clippy::too_many_lines,
    clippy::items_after_statements,
    clippy::assert_is_empty,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::match_wildcard_for_single_variants
)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use lockin_policy::CompiledBundle;
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Explanation, HitSource, Verdict, event as event_kind,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

pub mod alarm;
pub mod alarm_sounds;
pub mod alt_frontends;
mod android_logging;
pub mod app_lists;
pub mod block_release;
pub mod blocked_persist;
pub mod browser_packs;
pub mod browser_vpn;
pub mod browsing;
pub mod bundle_edit;
pub mod bundle_store;
pub mod clock;
pub mod commitment;
pub mod decommission;
pub mod domain_profiles;
pub mod edit;
mod envelope;
pub mod extension;
pub mod flow_edit;
pub mod flows;
pub mod hold;
pub mod hosts;
mod inject;
pub mod installed;
pub mod levels;
pub mod lifecycle;
pub mod link;
pub mod list_allows;
pub mod list_source;
pub mod lists;
pub mod net;
pub mod nfc_key;
pub mod night_contract;
pub mod night_runtime;
pub mod overwrite;
pub mod pass_runtime;
pub mod pass_store;
pub mod policy_store;
pub mod precision;
pub mod preview;
pub mod probe;
pub mod protection;
pub mod protection_buddy;
pub mod protection_routes;
pub mod protection_schedule;
pub mod qr_key;
pub mod rearm;
pub mod relay_note;
pub mod release;
pub mod runtime;
pub mod screen;
pub mod startup;
mod sync_apply;
pub mod sync_bridge;
pub mod tamper_log;
pub mod typed_challenge;
pub mod unknown_browser;
pub mod usage;
pub mod wind_down;
pub mod window;

#[cfg(test)]
mod install_gate;
#[cfg(test)]
mod pass_runtime_tests;
#[cfg(test)]
mod pass_store_tests;

pub use app_lists::{
    delete_app_list, note_os_app_categories, read_app_profiles, save_app_list,
    sync_os_app_categories,
};
pub use browser_vpn::{apply_block_browser_vpn_extensions, block_browser_vpn_extensions_active};
pub use browsing::enqueue_buddy_browsing;
pub use clock::{note_clock, trusted_clock};
pub use decommission::{
    apply_emergency, cancel_stored_decommission, decommission_eligible_at, decommission_verdict,
    request_stored_decommission, request_stored_decommission_layered,
    save_decommission_protection_plan, verify_stored_barrier,
};
pub use edit::{
    EditOutcome, begin_buddy_browsing_off, cancel_pending_edit, commit_flow_edit,
    commit_restore_bundle, complete_edit,
};
pub use extension::{
    ExposureDirectory, apply_signal_changed, publish_signal, register_extension,
    sync_extension_exposure,
};
pub use flow_edit::{BUNDLE_NAME, EDITS_NAME, apply_flow_edit, reapply_flow_edits};
pub use flows::GUARD_TAG;
pub use inject::{block_activity_bundle, block_surface_bundle};
pub use installed::{
    apply_extension_config, install_extension, reapply_installed_extensions, remove_extension,
};
pub use link::link_handoff;
pub use lists::is_suspected_nsfw_host;
pub use nfc_key::{NFC_PATH_ID, commit_nfc_key, fresh_nfc_payload, present_nfc_key};
pub use night_runtime::{
    drop_night_grants, pass_active_leases, pass_check_eligibility, pass_request_lease,
    read_night_runtime,
};
pub use overwrite::{apply_protect_app_overwrite, protect_app_overwrite_active};
pub use pass_runtime::{
    general_pass_active_leases, general_pass_request_lease, general_pass_revoke,
    read_general_pass_runtime,
};
pub use pass_store::{pass_store_get_seq, pass_store_seal, pass_store_unseal};
pub use protection::{
    BUDDY_PATH_ID, PASSPHRASE_PATH_ID, PHRASE_PATH_ID, TRUSTED_PERSON_PATH_ID, check_buddy_proof,
    check_protection_passphrase, check_protection_phrase, check_trusted_secret,
    request_protection_off, turn_on_protection, turn_on_protection_route,
};
pub use protection_routes::turn_on_protection_ways;
pub use protection_schedule::{
    ScheduledProtection, apply_scheduled_protection, cancel_scheduled_protection,
    reschedule_protection, schedule_protection,
};
pub use qr_key::{QR_PATH_ID, commit_qr_key, mint_qr_text, present_qr_key};
pub use rearm::{RearmOutcome, apply_due_rearms, cancel_rearm, schedule_rearm};
pub use release::verify_release_manifest;
pub use runtime::{
    acknowledge_outbox, active_package_suspensions, apply_event, read_outbox, read_runtime,
    record_package_strike, save_strike_policy, store_window_holds,
};
pub use screen::{
    screen_effective_cutoffs, screen_install_model, screen_observe, screen_open, screen_status,
    screen_watch_bundle,
};
#[cfg(not(feature = "harness"))]
pub use startup::device_startup_bundle;
#[cfg(feature = "harness")]
pub use startup::{
    BLOCK_FLOW_ID, DEMO_APP_ID, DEMO_FLOW_ID, DEMO_LEVEL_ID, device_startup_bundle,
    register_startup_extension, startup_bundle,
};
pub use tamper_log::{append_tamper, ensure_device_seed, set_device_seed, tamper_log};
pub use wind_down::{NO_WIND_DOWN, schedule_wind_down_warning};
pub use window::{window_event, window_surface_action};

struct CachedBundle {
    bytes: Vec<u8>,
    policy: Arc<PolicyBundle>,
    compiled: Arc<CompiledBundle>,
}

static BUNDLE_CACHE: Mutex<Option<CachedBundle>> = Mutex::new(None);

pub(crate) fn compiled_from(bytes: &[u8]) -> Result<Arc<CompiledBundle>, CoreError> {
    Ok(cached_bundle_from(bytes)?.1)
}

fn cached_bundle_from(bytes: &[u8]) -> Result<(Arc<PolicyBundle>, Arc<CompiledBundle>), CoreError> {
    let mut slot = BUNDLE_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = slot.as_ref()
        && cached.bytes == bytes
    {
        return Ok((Arc::clone(&cached.policy), Arc::clone(&cached.compiled)));
    }
    let bundle =
        PolicyBundle::decode(bytes).map_err(|error| decode_error("PolicyBundle", &error))?;
    let compiled = Arc::new(CompiledBundle::compile(bundle.clone()));
    let policy = Arc::new(bundle);
    *slot = Some(CachedBundle {
        bytes: bytes.to_vec(),
        policy: Arc::clone(&policy),
        compiled: Arc::clone(&compiled),
    });
    Ok((policy, compiled))
}

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("could not decode {kind}: {reason}")]
    Decode { kind: String, reason: String },
    /// A commitment transition was refused. `reason` is a stable token.
    #[error("{reason}")]
    Transition { reason: String },
    /// A network session call was refused. `reason` is a stable token.
    #[error("{reason}")]
    Network { reason: String },
    /// An extension manifest or signal was refused. `reason` is a stable token.
    #[error("{reason}")]
    Extension { reason: String },
    /// A bundle file could not be read or written. `reason` is a stable token or an IO line.
    #[error("{reason}")]
    Store { reason: String },
}

#[uniffi::export]
#[must_use]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Takes an encoded `PolicyBundle`, `EvalContext`, and `Event` and returns an encoded `Verdict`.
///
/// # Errors
/// Returns `CoreError::Decode` when any input is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn evaluate(bundle: Vec<u8>, context: Vec<u8>, event: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    android_logging::init();
    let started = std::time::Instant::now();
    let evaluated = (|| {
        let (policy, compiled) = cached_bundle_from(&bundle)?;
        let context = EvalContext::decode(context.as_slice())
            .map_err(|error| decode_error("EvalContext", &error))?;
        let mut event =
            Event::decode(event.as_slice()).map_err(|error| decode_error("Event", &error))?;
        expand_cross_platform_aliases(&policy, &mut event, None);
        let policy_revision = event.policy_revision;
        let verdict = compiled.evaluate(&context, &event);
        Ok::<_, CoreError>((verdict.decision, policy_revision, verdict.encode_to_vec()))
    })();
    let duration_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    match evaluated {
        Ok((decision, policy_revision, bytes)) => {
            let outcome = match Decision::try_from(decision).unwrap_or(Decision::Unspecified) {
                Decision::Allow => "allow",
                Decision::Warn => "warn",
                Decision::Friction => "friction",
                Decision::Block => "block",
                Decision::Unspecified => "unspecified",
            };
            if outcome == "block" {
                tracing::info!(
                    event = "LOCKIN_POLICY_EVALUATE",
                    outcome,
                    policy_revision,
                    duration_ms,
                    "policy evaluated"
                );
            } else {
                tracing::debug!(
                    event = "LOCKIN_POLICY_EVALUATE",
                    outcome,
                    policy_revision,
                    duration_ms,
                    "policy evaluated"
                );
            }
            Ok(bytes)
        }
        Err(error) => {
            let reason = match error {
                CoreError::Decode { .. } => "invalid_input",
                _ => "evaluation_failed",
            };
            tracing::warn!(
                event = "LOCKIN_POLICY_EVALUATE",
                outcome = "error",
                reason,
                duration_ms,
                "policy evaluation failed"
            );
            Err(error)
        }
    }
}

/// Evaluates a browser page event after adding selectors from the installed on-device site lists.
///
/// # Errors
/// Returns `CoreError::Decode` when an input protobuf is invalid.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn browser_page_check(
    files_dir: String,
    bundle: Vec<u8>,
    context: Vec<u8>,
    event: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let (policy, compiled) = cached_bundle_from(&bundle)?;
    let context = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    let mut event =
        Event::decode(event.as_slice()).map_err(|error| decode_error("Event", &error))?;
    let dir = Path::new(&files_dir);
    lists::note_site_list_dir(files_dir.clone());
    if !lists::browser_page_lists_ready(dir, &policy, &context) {
        return Ok(Verdict {
            decision: i32::from(Decision::Block),
            explanation: Some(Explanation {
                headline: "Lock-In couldn’t check this page.".to_owned(),
                detail: "A required site list isn’t ready. Reconnect and try again.".to_owned(),
                ..Explanation::default()
            }),
            ..Verdict::default()
        }
        .encode_to_vec());
    }
    if let Some(event_kind::Kind::Hit(hit)) = event.kind.as_mut() {
        let hosts = hit
            .selectors
            .iter()
            .filter(|selector| {
                selector.extension_id == "lockin.builtin.web" && selector.kind == "host"
            })
            .map(|selector| selector.key.clone())
            .collect::<Vec<_>>();
        for host in hosts {
            for selector in lists::browser_page_list_refs(dir, &policy, &context, &host) {
                if !hit.selectors.contains(&selector) {
                    hit.selectors.push(selector);
                }
            }
        }
        hit.source = i32::from(HitSource::Browser);
    }
    expand_cross_platform_aliases(&policy, &mut event, Some(dir));
    Ok(compiled.evaluate(&context, &event).encode_to_vec())
}

/// Expands app and web host selectors in a `SelectorHit` using the shared cross-platform
/// `catalog/services.json`, `app-profiles.pb` (`service_ids`), `alt-<service>.idx`, and
/// `domain-profiles.pb` so Android, Linux, web, media CDNs, and alternative frontends
/// enforce consistently with zero drift.
fn expand_cross_platform_aliases(
    bundle: &PolicyBundle,
    event: &mut Event,
    files_dir: Option<&Path>,
) {
    let Some(event_kind::Kind::Hit(hit)) = event.kind.as_mut() else {
        return;
    };
    let catalog = lockin_runtime::services::ServiceCatalog::global();
    let noted = files_dir.map(Path::to_path_buf).or_else(lists::noted_dir);
    let whole_host_services = whole_host_target_services(bundle, catalog);
    let mut additions = Vec::new();
    for sel in &hit.selectors {
        if sel.extension_id == "lockin.builtin.apps" && sel.kind == "app" {
            additions.extend(catalog.app_alias_selectors(&sel.key));
            if let Some(dir) = noted.as_deref() {
                for sid in hold::profile_service_ids(dir, &sel.key) {
                    additions.extend(catalog.app_selectors_for_id(&sid));
                }
            }
        } else if sel.extension_id == "lockin.builtin.web" && sel.kind == "host" {
            additions.extend(catalog.host_alias_selectors(&sel.key));
            if catalog.find_by_host(&sel.key).is_none()
                && let Some(service) = catalog.find_by_web_or_media_host(&sel.key)
                && whole_host_services.iter().any(|id| id == &service.id)
            {
                additions.extend(catalog.web_host_selectors_for_id(&service.id));
            }
            if let Some(dir) = noted.as_deref() {
                if let Some(sid) = alt_frontends::service_id_for_alt_host(dir, &sel.key)
                    && whole_host_services.iter().any(|id| id == &sid)
                {
                    additions.extend(catalog.web_host_selectors_for_id(&sid));
                }
                if alt_frontends::is_meta_redirector_host(dir, &sel.key) {
                    for sid in &whole_host_services {
                        if catalog.find_by_id(sid).is_some_and(|e| {
                            !e.libredirect_keys.is_empty() || !e.farside_types.is_empty()
                        }) {
                            additions.extend(catalog.web_host_selectors_for_id(sid));
                        }
                    }
                }
            }
        }
    }
    for extra in additions {
        if !hit.selectors.iter().any(|existing| {
            existing.extension_id == extra.extension_id
                && existing.kind == extra.kind
                && existing.key.eq_ignore_ascii_case(&extra.key)
        }) {
            hit.selectors.push(extra);
        }
    }
}

fn whole_host_target_services(
    bundle: &PolicyBundle,
    catalog: &lockin_runtime::services::ServiceCatalog,
) -> Vec<String> {
    let mut services = Vec::new();
    for flow in &bundle.flows {
        if !flow.enabled
            || flow.select_mode() == lockin_proto::policy::v1::SelectMode::AllExceptListed
        {
            continue;
        }
        for sel in &flow.selects {
            if sel.extension_id == "lockin.builtin.web"
                && sel.kind == "host"
                && !sel.key.is_empty()
                && !lists::has_path_scope(sel)
                && let Some(entry) = catalog.find_by_web_or_media_host(&sel.key)
                && !services.iter().any(|id| id == &entry.id)
            {
                services.push(entry.id.clone());
            }
        }
    }
    services
}

/// Takes an encoded `PolicyBundle` and `Verdict` and returns an encoded `BlockMoment`.
///
/// # Errors
/// Returns `CoreError::Decode` when either input is not valid protobuf.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn block_moment(
    bundle: Vec<u8>,
    verdict: Vec<u8>,
    now_unix_ms: i64,
    app_id: String,
) -> Result<Vec<u8>, CoreError> {
    let bundle = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    let verdict = lockin_proto::policy::v1::Verdict::decode(verdict.as_slice())
        .map_err(|error| decode_error("Verdict", &error))?;
    Ok(lockin_policy::block_moment(&bundle, &verdict, now_unix_ms, &app_id).encode_to_vec())
}

pub(crate) fn decode_error(kind: &str, error: &prost::DecodeError) -> CoreError {
    CoreError::Decode {
        kind: kind.to_owned(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::policy::v1::{Decision, Verdict};

    #[test]
    fn round_trips_through_bytes() {
        let encoded = evaluate(
            PolicyBundle::default().encode_to_vec(),
            EvalContext::default().encode_to_vec(),
            Event::default().encode_to_vec(),
        )
        .expect("empty messages decode");
        let verdict = Verdict::decode(encoded.as_slice()).expect("verdict decodes");
        assert_eq!(verdict.decision(), Decision::Allow);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            evaluate(vec![0xff, 0xff], Vec::new(), Vec::new()),
            Err(CoreError::Decode { kind, .. }) if kind == "PolicyBundle"
        ));
    }
}
