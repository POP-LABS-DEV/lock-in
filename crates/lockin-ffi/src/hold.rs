//! Hold new installs.
//!
//! The switch is `freeze_installs` on the active commitment level. Turning it on
//! needs no grant. Turning it off while the lock is on queues one challenge and
//! does not take a level-edit grant. At rank Off it writes immediately. While the
//! hold is on, a package add is blocked unless a live grant loosens that one install.

use std::path::Path;

use prost::Message;

use lockin_proto::commitment::v1::{
    AndroidProtections, AppReleaseWait, AppReleaseWaits, Commitment, Grant, Protections,
    grant_scope,
};
use lockin_proto::detect::v1::{
    AppProfile, AppProfileFile, ClassificationSource, ClassificationState, Detection,
    DetectionSource,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{Event, Flow, event};
use lockin_proto::sync::v1::PolicyBundle;

use crate::flow_edit::{self, FlowEditError};
use crate::{CoreError, decode_error};

const APPS: &str = "lockin.builtin.apps";
const HOLD_FLOW: &str = "hold-installs";
const HARD_FLOW: &str = "classify-block";
/// Not a user rule. The rules screen skips this tag.
pub(crate) const HOLD_TAG: &str = "hold-install";
const GRANT_NAME: &str = "hold_grant.pb";
const PROFILES_NAME: &str = "app-profiles.pb";
const WAITS_NAME: &str = "app-release-waits.pb";
const APP_GRANT: &str = "APP_RELEASE:MISSING_GRANT";
/// Categories the author and a protection pass may store.
const CATEGORIES: &[&str] = &[
    "browser",
    "gambling",
    "social",
    "dating",
    "nsfw",
    "games",
    "entertainment",
    "shopping",
    "news",
    "food",
    "productivity",
    "communication",
    "finance",
    "education",
    "health",
    "creativity",
    "travel",
    "tools",
    "other",
];

/// Writes `freeze_installs` on the active level and returns the bundle.
///
/// Turning it off while the active rank is above Off queues a challenge and leaves
/// the hold on. A grant does not skip that challenge. At rank Off the switch writes
/// immediately. Turning it on drops any stored grant and the held-package flow.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when the lock is on.
/// Returns [`CoreError::Store`] when the bundle file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_hold_installs(
    files_dir: String,
    hold: bool,
    grant: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(&files_dir);
    let mut bundle = read_bundle(dir)?;
    let commitment = bundle
        .commitment
        .get_or_insert_with(crate::startup::device_commitment);
    let level_id = active_id(commitment);
    let currently = freeze_of(commitment, &level_id);
    if currently && !hold && crate::flows::protection_active(Some(commitment)) {
        let current = commitment
            .levels
            .iter()
            .find(|level| level.id == level_id)
            .and_then(|level| level.protections.as_ref())
            .and_then(|protections| protections.android.clone())
            .unwrap_or(AndroidProtections {
                freeze_installs: true,
                ..AndroidProtections::default()
            });
        let mut proposed = current.clone();
        proposed.freeze_installs = false;
        let classified = lockin_policy::classify_android(&level_id, &current, proposed, true);
        if let Some(draft) = classified.pending.into_iter().next() {
            let edit = crate::edit::queue_one(dir, draft, now_unix_ms)?;
            return Err(crate::edit::edit_challenge(&edit));
        }
    }
    set_freeze(commitment, &level_id, hold);
    let commitment = commitment.clone();
    crate::bundle_store::store_commitment(&files_dir, commitment)?;
    if hold {
        clear_grant(dir)?;
        drop_flow(dir)?;
    } else {
        write_grant(dir, &grant)?;
        drop_flow(dir)?;
    }
    read_bundle(dir).map(|bundle| bundle.encode_to_vec())
}

/// Blocks `app_id` while hold-installs is on, and returns whether it was blocked.
///
/// A stored level-edit grant that covers the active level allows the install and
/// does not record the package. The block is a flow the next window evaluate reads,
/// so it holds without device owner. Device owner restrictions are applied by the host.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn hold_new_install(
    files_dir: String,
    app_id: String,
    now_unix_ms: i64,
) -> Result<bool, CoreError> {
    let app_id = app_id.trim();
    if app_id.is_empty() {
        return Ok(false);
    }
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let grant = read_grant(dir)?;
    if pinned_open(&bundle, app_id) || !install_blocked(&bundle, &grant, now_unix_ms) {
        return Ok(false);
    }
    remember(dir, app_id)?;
    Ok(true)
}

pub(crate) fn install_blocked(bundle: &PolicyBundle, grant: &[u8], now_unix_ms: i64) -> bool {
    let Some(commitment) = bundle.commitment.as_ref() else {
        return false;
    };
    let level_id = active_id(commitment);
    if !freeze_of(commitment, &level_id) {
        return false;
    }
    !grant_covers(grant, &level_id, now_unix_ms)
}

fn remember(dir: &Path, app_id: &str) -> Result<(), CoreError> {
    let bundle = read_bundle(dir)?;
    let mut flow = bundle
        .flows
        .iter()
        .find(|flow| flow.id == HOLD_FLOW)
        .cloned()
        .unwrap_or_else(|| fresh(app_id));
    if !flow.tags.iter().any(|tag| tag == HOLD_TAG) {
        flow.tags.push(HOLD_TAG.to_owned());
    }
    flow.enabled = true;
    let present = flow
        .selects
        .iter()
        .any(|selector| selector.kind == "app" && selector.key == app_id);
    if !present {
        flow.selects.push(app_selector(app_id));
    }
    flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), false)
        .map_err(|error| store_error(&error))?;
    Ok(())
}

fn drop_flow(dir: &Path) -> Result<(), CoreError> {
    let flow = Flow {
        id: HOLD_FLOW.to_owned(),
        ..Flow::default()
    };
    flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), true)
        .map_err(|error| store_error(&error))?;
    Ok(())
}

fn fresh(app_id: &str) -> Flow {
    crate::flows::selector_flow(
        HOLD_FLOW,
        "New installs",
        APPS,
        "app",
        app_id,
        "This app stays blocked until it is classified.",
        "A protection pass for this app can classify it.",
    )
}

fn app_selector(app_id: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.to_owned(),
        kind: "app".to_owned(),
        key: app_id.to_owned(),
        ..SelectorRef::default()
    }
}

fn active_id(commitment: &Commitment) -> String {
    if commitment
        .levels
        .iter()
        .any(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
    {
        return commitment.active_level_id.clone();
    }
    commitment
        .levels
        .iter()
        .find(|level| !level.id.is_empty())
        .map(|level| level.id.clone())
        .unwrap_or_default()
}

fn freeze_of(commitment: &Commitment, level_id: &str) -> bool {
    commitment
        .levels
        .iter()
        .find(|level| level.id == level_id)
        .and_then(|level| level.protections.as_ref())
        .and_then(|protections| protections.android.as_ref())
        .is_some_and(|android| android.freeze_installs)
}

fn set_freeze(commitment: &mut Commitment, level_id: &str, hold: bool) {
    if commitment.levels.is_empty() {
        *commitment = crate::startup::device_commitment();
    }
    let id = if level_id.is_empty() {
        active_id(commitment)
    } else {
        level_id.to_owned()
    };
    if commitment.active_level_id.is_empty() {
        commitment.active_level_id.clone_from(&id);
    }
    let Some(level) = commitment.levels.iter_mut().find(|level| level.id == id) else {
        return;
    };
    let protections = level.protections.get_or_insert_with(Protections::default);
    let android = protections
        .android
        .get_or_insert_with(AndroidProtections::default);
    android.freeze_installs = hold;
}

fn grant_covers(bytes: &[u8], level_id: &str, now_unix_ms: i64) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let Ok(grant) = Grant::decode(bytes) else {
        return false;
    };
    let Some(scope) = grant.scope.as_ref() else {
        return false;
    };
    let Some(grant_scope::Kind::LevelEdit(edit)) = scope.kind.as_ref() else {
        return false;
    };
    if !edit.level_id.is_empty() && edit.level_id != level_id {
        return false;
    }
    if !grant.reason.is_empty() && !grant.reason.contains("FREEZE_INSTALLS") {
        return false;
    }
    now_unix_ms >= grant.starts_at_unix_ms && now_unix_ms < grant.ends_at_unix_ms
}

pub(crate) fn read_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = flow_edit::read_bundle(dir).map_err(|error| store_error(&error))?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

fn read_grant(dir: &Path) -> Result<Vec<u8>, CoreError> {
    let path = dir.join(GRANT_NAME);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

fn write_grant(dir: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    if bytes.is_empty() {
        return clear_grant(dir);
    }
    std::fs::write(dir.join(GRANT_NAME), bytes).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

fn clear_grant(dir: &Path) -> Result<(), CoreError> {
    let path = dir.join(GRANT_NAME);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

pub(crate) fn pinned_open(bundle: &PolicyBundle, app_id: &str) -> bool {
    bundle
        .apps
        .as_ref()
        .is_some_and(|apps| apps.pinned_open_app_ids.iter().any(|id| id == app_id))
}

fn category_ok(id: &str) -> bool {
    CATEGORIES.contains(&id)
}

fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}

/// Stores the author's categories and drops this package from the hold.
///
/// `block` is ignored. The outright lock is deprecated, so this also drops a
/// leftover `classify-block` selector. An unknown category is `category`.
/// A pinned-open app is left off both flows.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when a category is outside the closed set.
/// Returns [`CoreError::Store`] when a bundle file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_app_classification(
    files_dir: String,
    app_id: String,
    categories: Vec<String>,
    block: bool,
    now_unix_ms: i64,
    service_ids: Vec<String>,
) -> Result<Vec<u8>, CoreError> {
    let app_id = app_id.trim();
    if app_id.is_empty() {
        return Err(refused("empty_app"));
    }
    if categories.is_empty() || categories.iter().any(|id| !category_ok(id)) {
        return Err(refused("category"));
    }
    let _ = block;
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let normalized_services = normalize_service_ids(&service_ids);
    if !pinned_open(&bundle, app_id) {
        store_profile(
            dir,
            app_id,
            &categories,
            &normalized_services,
            false,
            now_unix_ms,
        )?;
        drop_app(dir, HOLD_FLOW, app_id)?;
        drop_app(dir, HARD_FLOW, app_id)?;
    }
    read_bundle(dir).map(|bundle| bundle.encode_to_vec())
}

/// Hold-flow packages that do not yet have a stored profile.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn unclassified_holds(files_dir: String) -> Result<Vec<String>, CoreError> {
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    let known = read_profiles(dir)?
        .profiles
        .into_iter()
        .map(|profile| profile.app_id)
        .collect::<std::collections::BTreeSet<_>>();
    let mut ids = Vec::new();
    if let Some(flow) = bundle.flows.iter().find(|flow| flow.id == HOLD_FLOW) {
        for selector in &flow.selects {
            if selector.kind == "app" && !selector.key.is_empty() && !known.contains(&selector.key)
            {
                ids.push(selector.key.clone());
            }
        }
    }
    Ok(ids)
}

/// Copies stored categories onto a foreground event. A missing profile file leaves the event.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `event` is not an [`Event`].
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn with_app_categories(files_dir: String, event: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let mut decoded =
        Event::decode(event.as_slice()).map_err(|error| decode_error("Event", &error))?;
    let Some(event::Kind::Hit(hit)) = decoded.kind.as_mut() else {
        return Ok(event);
    };
    let app_id = if hit.app_id.is_empty() {
        hit.selectors
            .iter()
            .find(|selector| selector.kind == "app" && !selector.key.is_empty())
            .map(|selector| selector.key.clone())
            .unwrap_or_default()
    } else {
        hit.app_id.clone()
    };
    if app_id.is_empty() {
        return Ok(decoded.encode_to_vec());
    }
    let dir = Path::new(&files_dir);
    let bundle = read_bundle(dir)?;
    if pinned_open(&bundle, &app_id) {
        return Ok(decoded.encode_to_vec());
    }
    // A known browser is not Instagram. Content labels stay on the profile, but
    // they must not pull Samsung Internet into Social or Shortform.
    let mut labels = profile_categories(dir, &app_id)?;
    if lockin_phone_ui::is_catalog_browser(&app_id) {
        labels.retain(|id| id == "browser");
    } else {
        let catalog = lockin_runtime::services::ServiceCatalog::global();
        for sid in profile_service_ids(dir, &app_id) {
            for extra in catalog.app_selectors_for_id(&sid) {
                let present = hit.selectors.iter().any(|s| {
                    s.extension_id == extra.extension_id
                        && s.kind == extra.kind
                        && s.key.eq_ignore_ascii_case(&extra.key)
                });
                if !present {
                    hit.selectors.push(extra);
                }
            }
        }
    }
    for id in labels {
        let present = hit
            .selectors
            .iter()
            .any(|selector| selector.kind == "category" && selector.key == id);
        if present {
            continue;
        }
        hit.selectors.push(SelectorRef {
            extension_id: APPS.to_owned(),
            kind: "category".to_owned(),
            key: id,
            ..SelectorRef::default()
        });
    }
    let categories: Vec<String> = hit
        .selectors
        .iter()
        .filter(|selector| selector.kind == "category" && !selector.key.is_empty())
        .map(|selector| selector.key.clone())
        .collect();
    for list_id in lockin_policy::matching_app_list_ids(&bundle, &app_id, &categories) {
        let present = hit.selectors.iter().any(|selector| {
            selector.extension_id == APPS && selector.kind == "app_list" && selector.key == list_id
        });
        if present {
            continue;
        }
        hit.selectors.push(SelectorRef {
            extension_id: APPS.to_owned(),
            kind: "app_list".to_owned(),
            key: list_id,
            ..SelectorRef::default()
        });
    }
    Ok(decoded.encode_to_vec())
}

/// True when this package is on the hold, or still on a leftover outright lock.
///
/// A hold needs one closed category. A leftover lock may pass an empty category.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `not_held` or `category`.
pub(crate) fn prepare_release(dir: &Path, app_id: &str, category: &str) -> Result<(), CoreError> {
    let bundle = read_bundle(dir)?;
    let hard = listed(&bundle, HARD_FLOW, app_id);
    let held = listed(&bundle, HOLD_FLOW, app_id);
    if !hard && !held {
        return Err(refused("not_held"));
    }
    if category.is_empty() {
        if hard {
            return Ok(());
        }
        return Err(refused("category"));
    }
    if !category_ok(category) {
        return Err(refused("category"));
    }
    Ok(())
}

/// Drops one package when `grant` is a live [`AppRelease`](lockin_proto::commitment::v1::AppReleaseGrant) for it.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the grant, the category, or the package does not qualify.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn release_app(
    files_dir: String,
    app_id: String,
    grant: Vec<u8>,
    category: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let app_id = app_id.trim();
    let category = category.trim();
    let dir = Path::new(&files_dir);
    prepare_release(dir, app_id, category)?;
    if !app_grant_covers(&grant, app_id, now_unix_ms) {
        return Err(refused(APP_GRANT));
    }
    if !category.is_empty() {
        store_profile(dir, app_id, &[category.to_owned()], &[], true, now_unix_ms)?;
    }
    drop_app(dir, HOLD_FLOW, app_id)?;
    drop_app(dir, HARD_FLOW, app_id)?;
    clear_release_wait(dir, app_id)?;
    read_bundle(dir).map(|bundle| bundle.encode_to_vec())
}

/// `Some` when a route wait is already stamped for this package.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the wait file cannot be read.
pub(crate) fn release_wait(dir: &Path, app_id: &str) -> Result<Option<i64>, CoreError> {
    let waits = read_waits(dir)?;
    Ok(waits
        .waits
        .into_iter()
        .find(|wait| wait.app_id == app_id)
        .map(|wait| wait.eligible_at_unix_ms))
}

/// # Errors
///
/// Returns [`CoreError::Store`] when the wait file cannot be written.
pub(crate) fn stamp_release_wait(
    dir: &Path,
    app_id: &str,
    eligible_at_unix_ms: i64,
) -> Result<(), CoreError> {
    let mut waits = read_waits(dir)?;
    if let Some(wait) = waits.waits.iter_mut().find(|wait| wait.app_id == app_id) {
        wait.eligible_at_unix_ms = eligible_at_unix_ms;
    } else {
        waits.waits.push(AppReleaseWait {
            app_id: app_id.to_owned(),
            eligible_at_unix_ms,
        });
    }
    write_bytes(dir, WAITS_NAME, &waits.encode_to_vec())
}

pub(crate) fn clear_release_wait(dir: &Path, app_id: &str) -> Result<(), CoreError> {
    let mut waits = read_waits(dir)?;
    let before = waits.waits.len();
    waits.waits.retain(|wait| wait.app_id != app_id);
    if waits.waits.len() == before {
        return Ok(());
    }
    if waits.waits.is_empty() {
        return remove_file(dir, WAITS_NAME);
    }
    write_bytes(dir, WAITS_NAME, &waits.encode_to_vec())
}

fn listed(bundle: &PolicyBundle, flow_id: &str, app_id: &str) -> bool {
    bundle.flows.iter().any(|flow| {
        flow.id == flow_id
            && flow
                .selects
                .iter()
                .any(|selector| selector.kind == "app" && selector.key == app_id)
    })
}

fn drop_app(dir: &Path, flow_id: &str, app_id: &str) -> Result<(), CoreError> {
    let bundle = read_bundle(dir)?;
    let Some(mut flow) = bundle.flows.iter().find(|flow| flow.id == flow_id).cloned() else {
        return Ok(());
    };
    let before = flow.selects.len();
    flow.selects
        .retain(|selector| !(selector.kind == "app" && selector.key == app_id));
    if flow.selects.len() == before {
        return Ok(());
    }
    let remove = flow.selects.is_empty();
    flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), remove)
        .map(|_| ())
        .map_err(|error| store_error(&error))
}

fn normalize_service_ids(service_ids: &[String]) -> Vec<String> {
    let catalog = lockin_runtime::services::ServiceCatalog::global();
    let mut out = Vec::new();
    for raw in service_ids {
        let Some(entry) = catalog.find_by_id(raw) else {
            continue;
        };
        if !out.iter().any(|existing: &String| existing == &entry.id) {
            out.push(entry.id.clone());
        }
    }
    out
}

pub(crate) fn profile_service_ids(dir: &Path, app_id: &str) -> Vec<String> {
    let Ok(file) = read_profiles(dir) else {
        return Vec::new();
    };
    file.profiles
        .into_iter()
        .find(|profile| profile.app_id.eq_ignore_ascii_case(app_id))
        .map(|profile| profile.service_ids)
        .unwrap_or_default()
}

fn store_profile(
    dir: &Path,
    app_id: &str,
    categories: &[String],
    service_ids: &[String],
    user: bool,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let mut file = read_profiles(dir)?;
    file.profiles.retain(|profile| profile.app_id != app_id);
    let source = if user {
        ClassificationSource::User
    } else {
        ClassificationSource::Author
    };
    let detection = if user {
        DetectionSource::User
    } else {
        DetectionSource::Network
    };
    let state = if user {
        ClassificationState::Pinned
    } else {
        ClassificationState::Settled
    };
    file.profiles.push(AppProfile {
        app_id: app_id.to_owned(),
        categories: categories
            .iter()
            .map(|id| Detection {
                category_id: id.clone(),
                source: i32::from(detection),
                ..Detection::default()
            })
            .collect(),
        state: i32::from(state),
        source: i32::from(source),
        pinned_category_ids: if user {
            categories.to_vec()
        } else {
            Vec::new()
        },
        service_ids: service_ids.to_vec(),
        updated_at_unix_ms: now_unix_ms,
        ..AppProfile::default()
    });
    write_bytes(dir, PROFILES_NAME, &file.encode_to_vec())
}

fn profile_categories(dir: &Path, app_id: &str) -> Result<Vec<String>, CoreError> {
    let file = read_profiles(dir)?;
    let Some(profile) = file
        .profiles
        .into_iter()
        .find(|profile| profile.app_id == app_id)
    else {
        return Ok(Vec::new());
    };
    if !profile.pinned_category_ids.is_empty() {
        return Ok(profile.pinned_category_ids);
    }
    Ok(profile
        .categories
        .into_iter()
        .map(|detection| detection.category_id)
        .filter(|id| !id.is_empty())
        .collect())
}

pub(crate) fn read_profiles(dir: &Path) -> Result<AppProfileFile, CoreError> {
    match read_bytes(dir, PROFILES_NAME)? {
        None => Ok(AppProfileFile::default()),
        Some(bytes) => AppProfileFile::decode(bytes.as_slice())
            .map_err(|error| decode_error("AppProfileFile", &error)),
    }
}

pub(crate) fn write_profiles(dir: &Path, file: &AppProfileFile) -> Result<(), CoreError> {
    write_bytes(dir, PROFILES_NAME, &file.encode_to_vec())
}

fn read_waits(dir: &Path) -> Result<AppReleaseWaits, CoreError> {
    match read_bytes(dir, WAITS_NAME)? {
        None => Ok(AppReleaseWaits::default()),
        Some(bytes) => AppReleaseWaits::decode(bytes.as_slice())
            .map_err(|error| decode_error("AppReleaseWaits", &error)),
    }
}

fn app_grant_covers(bytes: &[u8], app_id: &str, now_unix_ms: i64) -> bool {
    let Ok(grant) = Grant::decode(bytes) else {
        return false;
    };
    let Some(scope) = grant.scope.as_ref() else {
        return false;
    };
    let Some(grant_scope::Kind::AppRelease(release)) = scope.kind.as_ref() else {
        return false;
    };
    release.app_id == app_id
        && now_unix_ms >= grant.starts_at_unix_ms
        && now_unix_ms < grant.ends_at_unix_ms
}

fn read_bytes(dir: &Path, name: &str) -> Result<Option<Vec<u8>>, CoreError> {
    match std::fs::read(dir.join(name)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

fn write_bytes(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), CoreError> {
    std::fs::write(dir.join(name), bytes).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

fn remove_file(dir: &Path, name: &str) -> Result<(), CoreError> {
    match std::fs::remove_file(dir.join(name)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

fn store_error(error: &FlowEditError) -> CoreError {
    CoreError::Store {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{GrantScope, LevelEditGrant, grant_scope};
    use lockin_proto::policy::v1::{Decision, EvalContext, Event, HitSource, SelectorHit, event};
    use prost::Message;

    const NOW: i64 = 1_700_000_000_000;
    const APP: &str = "com.example.new";

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("lockin-hold-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        path.to_str().expect("utf8").to_owned()
    }

    fn grant_for(level_id: &str, start: i64, end: i64) -> Vec<u8> {
        Grant {
            id: "grant-freeze".to_owned(),
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::LevelEdit(LevelEditGrant {
                    level_id: level_id.to_owned(),
                })),
            }),
            starts_at_unix_ms: start,
            ends_at_unix_ms: end,
            reason: "Allow a change to FREEZE_INSTALLS.".to_owned(),
            ..Grant::default()
        }
        .encode_to_vec()
    }

    fn verdict(bundle: &PolicyBundle, app_id: &str) -> Decision {
        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app_selector(app_id)],
                app_id: app_id.to_owned(),
                source: i32::from(HitSource::Install),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let encoded = crate::evaluate(
            bundle.encode_to_vec(),
            EvalContext::default().encode_to_vec(),
            event.encode_to_vec(),
        )
        .expect("evaluate");
        lockin_proto::policy::v1::Verdict::decode(encoded.as_slice())
            .expect("verdict")
            .decision()
    }

    #[test]
    fn an_install_is_blocked_while_hold_is_on_and_allowed_when_it_is_off() {
        let path = dir("switch");
        let held = apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        let bundle = PolicyBundle::decode(held.as_slice()).expect("bundle");
        assert!(install_blocked(&bundle, &[], NOW));
        assert!(hold_new_install(path.clone(), APP.to_owned(), NOW).expect("block"));
        let blocked = read_bundle(Path::new(&path)).expect("read");
        assert_eq!(verdict(&blocked, APP), Decision::Block);
        assert!(
            blocked
                .flows
                .iter()
                .any(|flow| flow.id == HOLD_FLOW && flow.tags.iter().any(|tag| tag == HOLD_TAG))
        );

        let level = active_id(bundle.commitment.as_ref().expect("commitment"));
        let grant = grant_for(&level, NOW - 1_000, NOW + 60_000);
        assert!(!install_blocked(&bundle, &grant, NOW));
        std::fs::write(Path::new(&path).join(GRANT_NAME), &grant).expect("grant file");
        assert!(
            !hold_new_install(path.clone(), "com.example.other".to_owned(), NOW).expect("loosened")
        );

        let released = apply_hold_installs(path.clone(), false, Vec::new(), NOW).expect("off");
        let open = PolicyBundle::decode(released.as_slice()).expect("open");
        assert!(!install_blocked(&open, &[], NOW));
        assert!(!hold_new_install(path.clone(), APP.to_owned(), NOW).expect("allowed"));
        let after = read_bundle(Path::new(&path)).expect("after");
        assert_eq!(verdict(&after, APP), Decision::Allow);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_expired_or_other_grant_does_not_loosen_the_hold() {
        let path = dir("grant");
        let commitment = held_device_lock();
        let bundle = PolicyBundle {
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        let expired = grant_for(crate::startup::DEMO_LEVEL_ID, NOW - 10_000, NOW - 1);
        let other = grant_for("some-other-level", NOW - 1_000, NOW + 60_000);
        let live = grant_for(crate::startup::DEMO_LEVEL_ID, NOW - 1_000, NOW + 60_000);
        assert!(install_blocked(&bundle, &expired, NOW));
        assert!(install_blocked(&bundle, &other, NOW));
        assert!(!install_blocked(&bundle, &live, NOW));
        let waiting = apply_hold_installs(path.clone(), false, live, NOW);
        assert!(
            waiting
                .expect_err("challenge")
                .to_string()
                .contains("EDIT_CHALLENGE")
        );
        let still = read_bundle(Path::new(&path)).expect("still");
        assert!(install_blocked(&still, &[], NOW));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_cleared_hold_on_the_device_lock_survives_startup() {
        let path = dir("restart");
        let commitment = held_device_lock();
        let bundle = PolicyBundle {
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        let waiting = apply_hold_installs(path.clone(), false, Vec::new(), NOW).expect_err("wait");
        let CoreError::Transition { reason } = waiting else {
            panic!("challenge");
        };
        let id = reason.lines().nth(1).expect("id").to_owned();
        crate::edit::complete_edit(
            path.clone(),
            id,
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
        )
        .expect("complete");
        let restarted = crate::startup::device_startup_bundle(
            path.clone(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            NOW,
        )
        .expect("startup");
        let bundle = PolicyBundle::decode(restarted.as_slice()).expect("bundle");
        let level = bundle
            .commitment
            .expect("commitment")
            .levels
            .into_iter()
            .find(|level| level.id == crate::startup::DEMO_LEVEL_ID)
            .expect("device lock");
        assert!(
            !level
                .protections
                .expect("protections")
                .android
                .expect("android")
                .freeze_installs
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_empty_commitment_can_hold_installs() {
        let path = dir("empty");
        let held = apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        let bundle = PolicyBundle::decode(held.as_slice()).expect("bundle");
        assert!(install_blocked(&bundle, &[], NOW));
        let commitment = bundle.commitment.expect("commitment");
        assert_ne!(commitment.levels.len(), 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn app_grant(app_id: &str) -> Vec<u8> {
        Grant {
            id: "app-release".to_owned(),
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::AppRelease(
                    lockin_proto::commitment::v1::AppReleaseGrant {
                        app_id: app_id.to_owned(),
                    },
                )),
            }),
            starts_at_unix_ms: NOW - 1_000,
            ends_at_unix_ms: NOW + 60_000,
            ..Grant::default()
        }
        .encode_to_vec()
    }

    #[test]
    fn a_classified_app_leaves_the_hold_and_keeps_its_category() {
        let path = dir("class");
        apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        assert!(hold_new_install(path.clone(), APP.to_owned(), NOW).expect("hold"));
        assert_eq!(
            unclassified_holds(path.clone()).expect("pending"),
            vec![APP.to_owned()]
        );
        apply_app_classification(
            path.clone(),
            APP.to_owned(),
            vec!["gambling".to_owned()],
            false,
            NOW,
            Vec::new(),
        )
        .expect("label");
        let bundle = read_bundle(Path::new(&path)).expect("bundle");
        assert!(!listed(&bundle, HOLD_FLOW, APP));
        assert_eq!(unclassified_holds(path.clone()).expect("none").len(), 0);
        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app_selector(APP)],
                app_id: APP.to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let enriched = with_app_categories(path.clone(), event.encode_to_vec()).expect("event");
        let decoded = Event::decode(enriched.as_slice()).expect("decode");
        let event::Kind::Hit(hit) = decoded.kind.expect("hit") else {
            panic!("hit");
        };
        assert!(
            hit.selectors
                .iter()
                .any(|selector| { selector.kind == "category" && selector.key == "gambling" })
        );
        let mut ruled = bundle;
        ruled.flows.push(crate::flows::selector_flow(
            "gambling-rule",
            "Gambling",
            APPS,
            "category",
            "gambling",
            "Gambling is blocked.",
            "This category is blocked.",
        ));
        assert_eq!(
            verdict_event(&ruled, &Event::decode(enriched.as_slice()).expect("again")),
            Decision::Block
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_block_flag_does_not_lock_the_app() {
        let path = dir("hard");
        apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        hold_new_install(path.clone(), APP.to_owned(), NOW).expect("hold");
        apply_app_classification(
            path.clone(),
            APP.to_owned(),
            vec!["browser".to_owned()],
            true,
            NOW,
            Vec::new(),
        )
        .expect("label");
        let after = read_bundle(Path::new(&path)).expect("after");
        assert!(!listed(&after, "classify-block", APP));
        assert!(!listed(&after, HOLD_FLOW, APP));
        assert_eq!(verdict(&after, APP), Decision::Allow);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_app_grant_clears_one_held_app() {
        let path = dir("one");
        apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        let other = "com.example.other";
        for app in [APP, other] {
            hold_new_install(path.clone(), app.to_owned(), NOW).expect("hold");
        }
        release_app(
            path.clone(),
            APP.to_owned(),
            app_grant(APP),
            "games".to_owned(),
            NOW,
        )
        .expect("release");
        let after = read_bundle(Path::new(&path)).expect("after");
        assert!(!listed(&after, HOLD_FLOW, APP));
        assert!(listed(&after, HOLD_FLOW, other));
        assert!(!listed(&after, "classify-block", APP));
        assert!(!listed(&after, "classify-block", other));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_catalog_browser_labeled_social_stays_off_the_social_list() {
        let path = dir("browser-social");
        flow_edit::write_bundle(Path::new(&path), &PolicyBundle::default().encode_to_vec())
            .expect("seed");
        let browser = "com.sec.android.app.sbrowser";
        apply_app_classification(
            path.clone(),
            browser.to_owned(),
            vec!["social".to_owned(), "entertainment".to_owned()],
            false,
            NOW,
            Vec::new(),
        )
        .expect("label browser");
        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app_selector(browser)],
                app_id: browser.to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let enriched =
            with_app_categories(path.clone(), event.encode_to_vec()).expect("browser event");
        let decoded = Event::decode(enriched.as_slice()).expect("decode");
        let event::Kind::Hit(hit) = decoded.kind.expect("hit") else {
            panic!("hit");
        };
        assert!(!hit.selectors.iter().any(|selector| {
            selector.kind == "category"
                && (selector.key == "social" || selector.key == "entertainment")
        }));
        assert!(!hit.selectors.iter().any(|selector| {
            selector.kind == "app_list"
                && (selector.key == "social" || selector.key == "shortform-video")
        }));
        assert!(
            hit.selectors
                .iter()
                .any(|selector| { selector.kind == "app_list" && selector.key == "browsers" })
        );

        apply_app_classification(
            path.clone(),
            "com.example.feed".to_owned(),
            vec!["social".to_owned()],
            false,
            NOW,
            Vec::new(),
        )
        .expect("label app");
        let app_event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app_selector("com.example.feed")],
                app_id: "com.example.feed".to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let app_enriched =
            with_app_categories(path.clone(), app_event.encode_to_vec()).expect("app event");
        let app_decoded = Event::decode(app_enriched.as_slice()).expect("decode app");
        let event::Kind::Hit(app_hit) = app_decoded.kind.expect("hit") else {
            panic!("hit");
        };
        assert!(
            app_hit
                .selectors
                .iter()
                .any(|selector| { selector.kind == "category" && selector.key == "social" })
        );
        // Social is a named-package list. A category label does not join it.
        assert!(
            !app_hit
                .selectors
                .iter()
                .any(|selector| { selector.kind == "app_list" && selector.key == "social" })
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn classified_service_ids_inherit_parent_service_app_rules() {
        let path = dir("service-ids");
        apply_hold_installs(path.clone(), true, Vec::new(), NOW).expect("on");
        let client = "com.example.thirdparty.yt";
        hold_new_install(path.clone(), client.to_owned(), NOW).expect("hold");
        apply_app_classification(
            path.clone(),
            client.to_owned(),
            vec!["entertainment".to_owned()],
            false,
            NOW,
            vec!["youtube".to_owned(), "unknown-service".to_owned()],
        )
        .expect("classify");
        assert_eq!(
            profile_service_ids(Path::new(&path), client),
            vec!["youtube".to_owned()]
        );

        let mut bundle = read_bundle(Path::new(&path)).expect("bundle");
        bundle.flows.push(crate::flows::selector_flow(
            "yt-app-rule",
            "YouTube",
            APPS,
            "app",
            "com.google.android.youtube",
            "YouTube is blocked.",
            "detail",
        ));
        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: vec![app_selector(client)],
                app_id: client.to_owned(),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let enriched = with_app_categories(path.clone(), event.encode_to_vec()).expect("enrich");
        assert_eq!(
            verdict_event(
                &bundle,
                &Event::decode(enriched.as_slice()).expect("decode")
            ),
            Decision::Block
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    /// Device lock with hold-new-installs already on. A fresh install leaves it off.
    fn held_device_lock() -> Commitment {
        let mut commitment = crate::startup::device_commitment();
        commitment.active_level_id = crate::startup::DEMO_LEVEL_ID.to_owned();
        set_freeze(&mut commitment, crate::startup::DEMO_LEVEL_ID, true);
        commitment
    }

    fn verdict_event(bundle: &PolicyBundle, event: &Event) -> Decision {
        let encoded = crate::evaluate(
            bundle.encode_to_vec(),
            EvalContext::default().encode_to_vec(),
            event.encode_to_vec(),
        )
        .expect("evaluate");
        lockin_proto::policy::v1::Verdict::decode(encoded.as_slice())
            .expect("verdict")
            .decision()
    }
}
