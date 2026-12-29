//! File merge for one saved flow.
//!
//! `applyFlowEdit` and `reapplyFlowEdits` are the device writers. The harness cannot
//! load that Kotlin, so it calls these functions and then `evaluate` on the bundle file.
//! One flow id is replaced or removed. The copy is `policy_flow_edits.pb`. A startup
//! seed can put that copy back, including the saved web config.

use std::fs;
use std::io;
use std::path::Path;

use prost::Message;

use lockin_phone_ui::WEB_EXTENSION;
use lockin_proto::extension::v1::InstalledExtension;
use lockin_proto::policy::v1::Flow;
use lockin_proto::sync::v1::{PolicyBundle, PolicyStore};

use crate::policy_store::{self, CommitError};

/// Legacy bundle file. A missing store imports this once. Same name as `PolicyBundleFile.NAME`.
pub const BUNDLE_NAME: &str = "policy_bundle.pb";

/// Saved flows kept beside the bundle. Same name as `FLOW_EDITS_NAME`.
pub const EDITS_NAME: &str = "policy_flow_edits.pb";

/// A flow or bundle the merge will not write.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FlowEditError {
    /// The bytes are not a flow, the id is empty, or the bundle does not decode.
    #[error("{0}")]
    Rejected(&'static str),
    /// The bundle directory could not be read or written.
    #[error("{0}")]
    Io(String),
}

impl FlowEditError {
    fn io(path: &Path, err: &io::Error) -> Self {
        Self::Io(format!("{}: {err}", path.display()))
    }
}

/// Merges one encoded flow into the bundle file and records that flow beside it.
///
/// `remove` drops that flow id. An empty id, or bytes that are not a flow, writes nothing.
///
/// # Errors
///
/// Returns [`FlowEditError::Rejected`] when the flow or the current bundle does not decode,
/// and [`FlowEditError::Io`] when the directory cannot be written.
pub fn apply_flow_edit(
    files_dir: &Path,
    flow_bytes: &[u8],
    remove: bool,
) -> Result<Vec<u8>, FlowEditError> {
    let incoming = parse_flow(flow_bytes)?;
    let current_bytes = read_bundle(files_dir)?;
    let merged = merge(&current_bytes, &incoming, remove)?;
    let edit_bytes = read_edits(files_dir)?;
    let edited = merge(&edit_bytes, &incoming, remove)?;
    let merged = if merged == current_bytes {
        merged
    } else {
        write_local_bundle(files_dir, &merged)?
    };
    if edited != edit_bytes {
        write_bytes(&files_dir.join(EDITS_NAME), &edited)?;
    }
    Ok(merged)
}

/// Puts saved flows, profiles, night plans, settings, the web extension config,
/// and a saved screen-sample interval back onto the bundle a startup seed just wrote.
///
/// Nothing saved leaves the bundle file alone. The web copy replaces that extension's
/// config and config type only. Skins and other extensions stay.
///
/// On a prod bundle (the device commitment has the off level, or `screen/eval-hold`
/// kept the previous file), flow ids `instagram` and `site-block` are dropped from
/// the edits file and from the live bundle. Those ids are the harness seed in
/// `startup_bundle`. A saved rule uses `rule-<microseconds>`, so this does not
/// remove one. The hold file itself is left in place. A harness seed has no off
/// level and no hold file, so reapply leaves those two flows on that bundle.
///
/// # Errors
///
/// Returns [`FlowEditError::Rejected`] when the bundle file is not a bundle, and
/// [`FlowEditError::Io`] when the file cannot be read or written.
pub fn reapply_flow_edits(files_dir: &Path) -> Result<Vec<u8>, FlowEditError> {
    let edit_bytes = read_edits(files_dir)?;
    let mut edits = parse_edits(&edit_bytes);
    if drop_phantom_flows(&mut edits) {
        write_edits(files_dir, &edits.encode_to_vec())?;
    }
    let mut current = read_bundle(files_dir)?;
    if edits_need_reapply(&edits) {
        for flow in &edits.flows {
            if flow.id.is_empty() {
                continue;
            }
            current = merge(&current, flow, false)?;
        }
        current = restore_saved(&current, &edits)?;
        current = restore_web(&current, &edits)?;
    }
    current = strip_core_surface_bytes(&current)?;
    current = strip_phantom_live(files_dir, &current)?;
    let on_disk = read_bundle(files_dir)?;
    if current != on_disk {
        write_bundle(files_dir, &current)?;
    }
    Ok(current)
}

fn edits_need_reapply(edits: &PolicyBundle) -> bool {
    !edits.flows.is_empty()
        || !edits.profiles.is_empty()
        || !edits.night_plans.is_empty()
        || edits.settings.is_some()
        || edits.web.is_some()
        || edits.surfaces.is_some()
        || edits.context.is_some()
        || edits.calendar.is_some()
        || edits.download_protection.is_some()
        || edits.driving.is_some()
        || edits.categories.is_some()
        || edits.screen_watch.is_some()
        || !edits.device_overrides.is_empty()
        || edits
            .apps
            .as_ref()
            .is_some_and(|apps| !apps.app_lists.is_empty() || apps.strike_policy.is_some())
        || edits.extensions.iter().any(is_web_extension)
}

fn is_phantom_flow(id: &str) -> bool {
    matches!(id, "instagram" | "site-block")
}

fn drop_phantom_flows(edits: &mut PolicyBundle) -> bool {
    let before = edits.flows.len();
    edits.flows.retain(|flow| !is_phantom_flow(&flow.id));
    edits.flows.len() != before
}

/// Prod reapply. The harness seed from `startup_bundle` has no off level.
fn prod_reapply(files_dir: &Path, bundle: &PolicyBundle) -> bool {
    files_dir.join("screen/eval-hold").is_file()
        || bundle.commitment.as_ref().is_some_and(|commitment| {
            commitment
                .levels
                .iter()
                .any(|level| level.id == crate::startup::OFF_LEVEL_ID)
        })
}

fn strip_phantom_live(files_dir: &Path, current: &[u8]) -> Result<Vec<u8>, FlowEditError> {
    let mut bundle = PolicyBundle::decode(current)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    if !prod_reapply(files_dir, &bundle) {
        return Ok(current.to_vec());
    }
    let before = bundle.flows.len();
    bundle.flows.retain(|flow| !is_phantom_flow(&flow.id));
    if bundle.flows.len() == before {
        return Ok(current.to_vec());
    }
    bundle.revision += 1;
    Ok(bundle.encode_to_vec())
}

fn is_web_extension(installed: &InstalledExtension) -> bool {
    installed
        .manifest
        .as_ref()
        .is_some_and(|manifest| manifest.id == WEB_EXTENSION)
}

fn restore_web(current_bytes: &[u8], edits: &PolicyBundle) -> Result<Vec<u8>, FlowEditError> {
    let Some(saved) = saved_web(edits) else {
        return Ok(current_bytes.to_vec());
    };
    let mut bundle = PolicyBundle::decode(current_bytes)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    bundle.web = Some(saved);
    Ok(bundle.encode_to_vec())
}

fn saved_web(edits: &PolicyBundle) -> Option<lockin_proto::builtin::v1::WebConfig> {
    if let Some(web) = edits.web.clone() {
        return Some(web);
    }
    let installed = edits
        .extensions
        .iter()
        .find(|installed| is_web_extension(installed))?;
    lockin_proto::builtin::v1::WebConfig::decode(installed.config.as_slice()).ok()
}

pub(crate) fn strip_core_surfaces(bundle: &mut PolicyBundle) {
    const CORE: &[&str] = &[
        "lockin.builtin.apps",
        "lockin.builtin.web",
        "lockin.builtin.quick_settings",
        "lockin.builtin.settings_guard",
    ];
    bundle.extensions.retain(|installed| {
        installed
            .manifest
            .as_ref()
            .is_none_or(|manifest| !CORE.contains(&manifest.id.as_str()))
    });
}

fn strip_core_surface_bytes(current: &[u8]) -> Result<Vec<u8>, FlowEditError> {
    let mut bundle = PolicyBundle::decode(current)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    let before = bundle.extensions.len();
    strip_core_surfaces(&mut bundle);
    if bundle.extensions.len() == before {
        return Ok(current.to_vec());
    }
    Ok(bundle.encode_to_vec())
}

fn parse_flow(flow_bytes: &[u8]) -> Result<Flow, FlowEditError> {
    let flow = Flow::decode(flow_bytes)
        .map_err(|_| FlowEditError::Rejected("Flow bytes are not a policy flow."))?;
    if flow.id.is_empty() {
        return Err(FlowEditError::Rejected("Flow id is empty."));
    }
    Ok(flow)
}

pub(crate) fn parse_edits(encoded: &[u8]) -> PolicyBundle {
    PolicyBundle::decode(encoded).unwrap_or_default()
}

fn restore_saved(current_bytes: &[u8], edits: &PolicyBundle) -> Result<Vec<u8>, FlowEditError> {
    let has_apps = edits
        .apps
        .as_ref()
        .is_some_and(|apps| !apps.app_lists.is_empty() || apps.strike_policy.is_some());
    let has_extra = edits.surfaces.is_some()
        || edits.context.is_some()
        || edits.calendar.is_some()
        || edits.download_protection.is_some()
        || edits.driving.is_some()
        || edits.categories.is_some()
        || edits.screen_watch.is_some()
        || !edits.device_overrides.is_empty();
    if edits.profiles.is_empty()
        && edits.night_plans.is_empty()
        && edits.settings.is_none()
        && !has_apps
        && !has_extra
    {
        return Ok(current_bytes.to_vec());
    }
    let mut bundle = PolicyBundle::decode(current_bytes)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    for profile in &edits.profiles {
        match bundle
            .profiles
            .iter_mut()
            .find(|item| item.id == profile.id)
        {
            Some(stored) => stored.clone_from(profile),
            None => bundle.profiles.push(profile.clone()),
        }
    }
    for plan in &edits.night_plans {
        match bundle
            .night_plans
            .iter_mut()
            .find(|item| item.id == plan.id)
        {
            Some(stored) => stored.clone_from(plan),
            None => bundle.night_plans.push(plan.clone()),
        }
    }
    if edits.settings.is_some() {
        bundle.settings.clone_from(&edits.settings);
    }
    if let Some(saved_apps) = edits.apps.as_ref()
        && has_apps
    {
        let apps = bundle
            .apps
            .get_or_insert_with(lockin_proto::builtin::v1::AppsConfig::default);
        for list in &saved_apps.app_lists {
            match apps.app_lists.iter_mut().find(|item| item.id == list.id) {
                Some(stored) => stored.clone_from(list),
                None => apps.app_lists.push(list.clone()),
            }
        }
        if saved_apps.strike_policy.is_some() {
            apps.strike_policy.clone_from(&saved_apps.strike_policy);
        }
    }
    if edits.surfaces.is_some() {
        bundle.surfaces.clone_from(&edits.surfaces);
    }
    if edits.context.is_some() {
        bundle.context.clone_from(&edits.context);
    }
    if edits.calendar.is_some() {
        bundle.calendar.clone_from(&edits.calendar);
    }
    if edits.download_protection.is_some() {
        bundle
            .download_protection
            .clone_from(&edits.download_protection);
    }
    if edits.driving.is_some() {
        bundle.driving.clone_from(&edits.driving);
    }
    if edits.categories.is_some() {
        bundle.categories.clone_from(&edits.categories);
    }
    if edits.screen_watch.is_some() {
        bundle.screen_watch.clone_from(&edits.screen_watch);
    }
    for (dev_id, ov) in &edits.device_overrides {
        bundle.device_overrides.insert(dev_id.clone(), ov.clone());
    }
    bundle.revision += 1;
    Ok(bundle.encode_to_vec())
}

fn merge(current_bytes: &[u8], incoming: &Flow, remove: bool) -> Result<Vec<u8>, FlowEditError> {
    let current = PolicyBundle::decode(current_bytes)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    let mut found = false;
    let mut flows = Vec::with_capacity(current.flows.len().saturating_add(1));
    for flow in &current.flows {
        if flow.id == incoming.id {
            found = true;
            if !remove {
                flows.push(incoming.clone());
            }
        } else {
            flows.push(flow.clone());
        }
    }
    if remove && !found {
        return Ok(current_bytes.to_vec());
    }
    if !remove && !found {
        flows.push(incoming.clone());
    }
    let revision = current.revision + 1;
    let mut updated = current;
    updated.flows = flows;
    updated.revision = revision;
    Ok(updated.encode_to_vec())
}

/// True when `policy_store.pb` is present and decodes.
///
/// A missing file is false. The legacy `policy_bundle.pb` name does not count.
#[must_use]
pub fn has_policy_store(files_dir: &Path) -> bool {
    matches!(policy_store::stored_bundle(files_dir), Ok(Some(_)))
}

pub(crate) fn read_bundle(files_dir: &Path) -> Result<Vec<u8>, FlowEditError> {
    match policy_store::stored_bundle(files_dir).map_err(commit_err)? {
        Some(bytes) => Ok(bytes),
        None => import_or_empty(files_dir),
    }
}

/// Publishes `bytes` as `bundle_wire` through [`policy_store::commit`].
///
/// The bytes are stored as given. An existing [`RuntimeState`] is copied forward.
/// The revision inside `bytes` is the revision this commit publishes.
///
/// # Errors
///
/// Returns [`FlowEditError::Io`] when the directory cannot be written or the
/// stored revision does not match.
/// Returns [`FlowEditError::Rejected`] when the store file is not a store.
pub(crate) fn write_bundle(files_dir: &Path, bytes: &[u8]) -> Result<(), FlowEditError> {
    let open = policy_store::open_store(files_dir).map_err(commit_err)?;
    let (expected_revision, expected_state, runtime) = match open {
        Some(open) => (open.revision, open.state_revision, open.runtime),
        None => (0, 0, None),
    };
    let next = PolicyStore {
        bundle_wire: bytes.to_vec(),
        runtime,
    };
    policy_store::commit(
        files_dir,
        expected_revision,
        expected_state,
        &next.encode_to_vec(),
    )
    .map_err(commit_err)
}

/// Stamps CRDT Lamport clocks and tombstones for any local edits in `bytes` relative to the
/// currently stored bundle in `files_dir`, then publishes the stamped bundle.
///
/// Remote restores and startup seeds should call [`write_bundle`] directly so incoming clocks
/// are preserved verbatim without re-stamping.
pub(crate) fn write_local_bundle(files_dir: &Path, bytes: &[u8]) -> Result<Vec<u8>, FlowEditError> {
    let before = policy_store::stored_bundle(files_dir)
        .map_err(commit_err)?
        .and_then(|raw| PolicyBundle::decode(raw.as_slice()).ok())
        .unwrap_or_default();
    let mut after = PolicyBundle::decode(bytes)
        .map_err(|_| FlowEditError::Rejected("Policy bundle bytes are not a bundle."))?;
    let device_id = local_device_id(files_dir);
    let trusted =
        crate::clock::trusted_clock(files_dir.to_string_lossy().into_owned()).instant_unix_ms;
    let wall = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let now_ms = if trusted > 0 { trusted } else { wall };
    lockin_runtime::lamport::stamp_bundle_diff(&before, &mut after, &device_id, now_ms);
    let stamped = after.encode_to_vec();
    write_bundle(files_dir, &stamped)?;
    Ok(stamped)
}

fn local_device_id(files_dir: &Path) -> String {
    if let Ok(pk) = fs::read(files_dir.join("device_public_key"))
        && let Ok(arr) = <[u8; 32]>::try_from(pk.as_slice())
    {
        return lockin_crypto::device_id(&arr);
    }
    if let Ok(text) = fs::read_to_string(files_dir.join("buddy").join("relay-device.json"))
        && let Some(id) = extract_json_string(&text, "deviceId")
        && !id.is_empty()
    {
        return id;
    }
    "local".to_owned()
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let after_key = json.split_once(&needle)?.1;
    let after_colon = after_key.split_once(':')?.1.trim_start();
    let rest = after_colon.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

/// Directory plus the bundle bytes. Kotlin's one writer calls this.
///
/// # Errors
///
/// Returns [`crate::CoreError::Store`] when the commit does not replace the file.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn publish_bundle(files_dir: String, bytes: Vec<u8>) -> Result<(), crate::CoreError> {
    write_bundle(Path::new(&files_dir), &bytes).map_err(|err| crate::CoreError::Store {
        reason: err.to_string(),
    })
}

fn import_or_empty(dir: &Path) -> Result<Vec<u8>, FlowEditError> {
    let Some(bytes) = legacy_bytes(dir)? else {
        return Ok(PolicyBundle::default().encode_to_vec());
    };
    import_legacy(dir, &bytes)?;
    policy_store::stored_bundle(dir)
        .map_err(commit_err)?
        .ok_or_else(|| FlowEditError::Io("import did not create the store".to_owned()))
}

fn legacy_bytes(dir: &Path) -> Result<Option<Vec<u8>>, FlowEditError> {
    let path = dir.join(BUNDLE_NAME);
    match fs::metadata(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(FlowEditError::io(&path, &err)),
        Ok(meta) if !meta.is_file() || meta.len() == 0 => Ok(None),
        Ok(_) => fs::read(&path)
            .map(Some)
            .map_err(|err| FlowEditError::io(&path, &err)),
    }
}

fn import_legacy(dir: &Path, bytes: &[u8]) -> Result<(), FlowEditError> {
    let next = PolicyStore {
        bundle_wire: bytes.to_vec(),
        runtime: None,
    }
    .encode_to_vec();
    match policy_store::commit(dir, 0, 0, &next) {
        Ok(()) => Ok(()),
        Err(CommitError::Stale) => Ok(()),
        Err(error) => Err(commit_err(error)),
    }
}

fn commit_err(error: CommitError) -> FlowEditError {
    match error {
        CommitError::Stale => FlowEditError::Io("stale".to_owned()),
        CommitError::Corrupt => FlowEditError::Rejected("Policy store bytes are not a store."),
        CommitError::Io(reason) => FlowEditError::Io(reason),
    }
}

pub(crate) fn write_edits(files_dir: &Path, bytes: &[u8]) -> Result<(), FlowEditError> {
    write_bytes(&files_dir.join(EDITS_NAME), bytes)
}

pub(crate) fn read_edits(files_dir: &Path) -> Result<Vec<u8>, FlowEditError> {
    let bytes = read_raw(&files_dir.join(EDITS_NAME))?;
    if PolicyBundle::decode(bytes.as_slice()).is_err() {
        return Ok(PolicyBundle::default().encode_to_vec());
    }
    Ok(bytes)
}

fn read_raw(path: &Path) -> Result<Vec<u8>, FlowEditError> {
    match fs::metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Ok(PolicyBundle::default().encode_to_vec())
        }
        Err(err) => Err(FlowEditError::io(path, &err)),
        Ok(meta) if !meta.is_file() || meta.len() == 0 => {
            Ok(PolicyBundle::default().encode_to_vec())
        }
        Ok(_) => fs::read(path).map_err(|err| FlowEditError::io(path, &err)),
    }
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), FlowEditError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| FlowEditError::io(parent, &err))?;
    }
    fs::write(path, bytes).map_err(|err| FlowEditError::io(path, &err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::sync::v1::PolicyStore;
    use prost::Message;

    fn phantom(id: &str, summary: &str) -> Flow {
        Flow {
            id: id.to_owned(),
            enabled: true,
            summary: summary.to_owned(),
            ..Flow::default()
        }
    }

    fn user_rule() -> Flow {
        Flow {
            id: "rule-1700000000000000".to_owned(),
            enabled: true,
            summary: "Chrome is blocked.".to_owned(),
            ..Flow::default()
        }
    }

    #[test]
    fn prod_reapply_drops_instagram_and_site_block() {
        let dir = std::env::temp_dir().join(format!(
            "lockin-phantom-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let hold = dir.join("screen/eval-hold");
        fs::create_dir_all(hold.parent().expect("screen")).expect("screen");
        fs::write(&hold, b"hold").expect("hold");

        let startup = crate::startup::device_startup_bundle(
            dir.to_string_lossy().to_string(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            1,
        )
        .expect("device startup");
        let mut seeded = PolicyBundle::decode(startup.as_slice()).expect("bundle");
        seeded
            .flows
            .push(phantom("instagram", "Instagram is blocked."));
        seeded
            .flows
            .push(phantom("site-block", "This site is blocked."));
        seeded.flows.push(user_rule());
        write_bundle(&dir, &seeded.encode_to_vec()).expect("bundle");

        let mut edits = PolicyBundle::default();
        edits
            .flows
            .push(phantom("instagram", "Instagram is blocked."));
        edits
            .flows
            .push(phantom("site-block", "This site is blocked."));
        edits.flows.push(user_rule());
        write_edits(&dir, &edits.encode_to_vec()).expect("edits");

        let restored = PolicyBundle::decode(reapply_flow_edits(&dir).expect("reapply").as_slice())
            .expect("restored");
        assert!(restored.flows.iter().all(|flow| !is_phantom_flow(&flow.id)));
        assert!(
            restored
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1700000000000000")
        );
        assert!(
            restored
                .flows
                .iter()
                .any(|flow| { flow.tags.iter().any(|tag| tag == crate::flows::GUARD_TAG) })
        );
        let saved = parse_edits(&read_edits(&dir).expect("edits"));
        assert!(saved.flows.iter().all(|flow| !is_phantom_flow(&flow.id)));
        assert!(
            saved
                .flows
                .iter()
                .any(|flow| flow.id == "rule-1700000000000000")
        );
        assert!(hold.is_file());

        let harness_dir = dir.join("harness");
        fs::create_dir_all(&harness_dir).expect("harness");
        let seed = crate::startup::startup_bundle(
            "Google".to_owned(),
            "sdk_gphone64_x86_64".to_owned(),
            "com.android.settings".to_owned(),
            0,
        );
        write_bundle(&harness_dir, &seed).expect("seed");
        let kept = PolicyBundle::decode(
            reapply_flow_edits(&harness_dir)
                .expect("harness")
                .as_slice(),
        )
        .expect("kept");
        assert!(kept.flows.iter().any(|flow| flow.id == "instagram"));
        assert!(kept.flows.iter().any(|flow| flow.id == "site-block"));

        let _ = fs::remove_dir_all(&dir);
    }

    fn scratch(label: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lockin-flow-store-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn marked(revision: i64, id: &str) -> Vec<u8> {
        PolicyBundle {
            revision,
            flows: vec![Flow {
                id: id.to_owned(),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        }
        .encode_to_vec()
    }

    #[test]
    fn write_bundle_publishes_the_second_revision_and_a_stale_commit_keeps_it() {
        let dir = scratch("seq");
        let first = marked(1, "first");
        let second = marked(2, "second");
        write_bundle(&dir, &first).expect("first");
        let with_runtime = PolicyStore {
            bundle_wire: first.clone(),
            runtime: Some(lockin_proto::sync::v1::RuntimeState {
                state_revision: 4,
                ..lockin_proto::sync::v1::RuntimeState::default()
            }),
        };
        crate::policy_store::commit(&dir, 1, 0, &with_runtime.encode_to_vec()).expect("runtime");
        write_bundle(&dir, &second).expect("second");
        let before = fs::read(dir.join("policy_store.pb")).expect("store");
        let stored = PolicyStore::decode(before.as_slice()).expect("store");
        assert_eq!(stored.bundle_wire, second);
        assert_eq!(stored.runtime.expect("runtime").state_revision, 4);
        let stale = PolicyStore {
            bundle_wire: first,
            runtime: Some(lockin_proto::sync::v1::RuntimeState {
                state_revision: 9,
                ..lockin_proto::sync::v1::RuntimeState::default()
            }),
        };
        assert_eq!(
            crate::policy_store::commit(&dir, 1, 4, &stale.encode_to_vec()).unwrap_err(),
            crate::policy_store::CommitError::Stale
        );
        assert_eq!(fs::read(dir.join("policy_store.pb")).expect("kept"), before);
        assert!(!dir.join(BUNDLE_NAME).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_bundle_file_imports_once() {
        let dir = scratch("import");
        let bytes = marked(4, "kept");
        fs::write(dir.join(BUNDLE_NAME), &bytes).expect("legacy");
        assert!(!dir.join("policy_store.pb").exists());
        assert_eq!(read_bundle(&dir).expect("import"), bytes);
        let store = fs::read(dir.join("policy_store.pb")).expect("store");
        fs::write(dir.join(BUNDLE_NAME), b"rewritten-legacy").expect("rewrite");
        assert_eq!(read_bundle(&dir).expect("second"), bytes);
        assert_eq!(fs::read(dir.join("policy_store.pb")).expect("store"), store);
        let _ = fs::remove_dir_all(&dir);
    }
}
