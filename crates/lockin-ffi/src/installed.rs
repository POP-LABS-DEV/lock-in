//! User and third-party packs beside the policy bundle.
//!
//! Builtins stay in the startup seed. This file is only the rows the user installed.
//! `files_dir/extensions/<id>/` is reserved and left empty. List bodies are not stored here.

use std::fs;
use std::io;
use std::path::Path;

use prost::Message;

use lockin_proto::extension::v1::{
    ExtensionManifest, ExtensionOrigin, ExtensionPack, InstalledExtension, InstalledExtensionSet,
};
use lockin_proto::policy::v1::Flow;
use lockin_proto::sync::v1::{ItemKind, PolicyBundle, Tombstone};

use crate::flow_edit::{self, FlowEditError};
use crate::{CoreError, decode_error};

const SET_NAME: &str = "installed-extensions.pb";
const PACK_CONFIG: &str = "lockin.extension.v1.ExtensionPack";
const PHONE_PREFIX: &str = "lockin.phone.";

/// Installs one pack into the side file and the bundle the next evaluate reads.
///
/// Builtin origin is refused. An id that is already a builtin is refused. The signature is
/// not checked. Config is an [`ExtensionPack`]. The returned bytes are the bundle.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the manifest does not decode.
/// Returns [`CoreError::Extension`] when the manifest is invalid, the origin is builtin,
/// or that id is already installed as a builtin.
/// Returns [`CoreError::Store`] when the directory cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn install_extension(
    files_dir: String,
    manifest: Vec<u8>,
    config: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(&files_dir);
    let mut manifest = ExtensionManifest::decode(manifest.as_slice())
        .map_err(|error| decode_error("ExtensionManifest", &error))?;
    crate::extension::validate_manifest(&manifest)?;
    if manifest.origin() == ExtensionOrigin::Builtin {
        return Err(refused("builtin-origin"));
    }
    if core_surface(&manifest.id) {
        return Err(refused("builtin-locked"));
    }
    let mut bundle = read_policy(dir)?;
    if builtin_installed(&bundle, &manifest.id) {
        return Err(refused("builtin-locked"));
    }
    if manifest.config_type.is_empty() {
        PACK_CONFIG.clone_into(&mut manifest.config_type);
    }
    let id = manifest.id.clone();
    let row = InstalledExtension {
        manifest: Some(manifest),
        enabled: true,
        config,
        installed_at_unix_ms: now_unix_ms,
    };
    upsert(&mut bundle.extensions, row.clone());
    bundle
        .tombstones
        .retain(|tomb| !(tomb.item_id == id && tomb.kind() == ItemKind::Extension));
    bundle.revision += 1;
    let mut set = read_set(dir)?.unwrap_or_default();
    set.extensions.retain(|row| !is_builtin_row(row));
    upsert(&mut set.extensions, row);
    reserve_dir(dir, &id)?;
    write_policy(dir, &bundle)?;
    write_set(dir, &set)?;
    let encoded = bundle.encode_to_vec();
    let _exposure = crate::extension::sync_extension_exposure(encoded.clone())?;
    Ok(encoded)
}

/// Drops a user pack. Builtins and `lockin.phone.*` are refused.
///
/// A flow whose every select uses this id is disabled and kept. A flow that also selects
/// something else loses only this pack's selectors. A tombstone is written.
///
/// # Errors
///
/// Returns [`CoreError::Extension`] with `builtin-locked` or `not-installed`, and
/// [`CoreError::Store`] when a file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn remove_extension(
    files_dir: String,
    extension_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    if extension_id.is_empty() {
        return Err(refused("empty-id"));
    }
    if extension_id.starts_with(PHONE_PREFIX) || core_surface(&extension_id) {
        return Err(refused("builtin-locked"));
    }
    let dir = Path::new(&files_dir);
    let bundle = read_policy(dir)?;
    if builtin_installed(&bundle, &extension_id) {
        return Err(refused("builtin-locked"));
    }
    let set = read_set(dir)?.unwrap_or_default();
    let in_bundle = bundle
        .extensions
        .iter()
        .any(|row| row_id(row) == extension_id);
    let in_set = set.extensions.iter().any(|row| row_id(row) == extension_id);
    if !in_bundle && !in_set {
        return Err(refused("not-installed"));
    }
    if crate::flows::protection_active(bundle.commitment.as_ref()) {
        let edit = crate::edit::queue_one(
            dir,
            lockin_policy::pending_extension_remove(&extension_id),
            now_unix_ms,
        )?;
        return Err(crate::edit::edit_challenge(&edit));
    }
    remove_extension_now(&files_dir, &extension_id, now_unix_ms)
}

/// Deletes a pack that already passed the builtin and installed checks.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when a file cannot be written.
pub(crate) fn remove_extension_now(
    files_dir: &str,
    extension_id: &str,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(files_dir);
    let bundle = read_policy(dir)?;
    let changed = flows_after_remove(&bundle, extension_id);
    for flow in &changed {
        flow_edit::apply_flow_edit(dir, &flow.encode_to_vec(), false)
            .map_err(|err| flow_err(&err))?;
    }
    let mut bundle = read_policy(dir)?;
    bundle.extensions.retain(|row| row_id(row) != extension_id);
    push_tombstone(&mut bundle, extension_id, now_unix_ms);
    bundle.revision += 1;
    let mut set = read_set(dir)?.unwrap_or_default();
    set.extensions.retain(|row| row_id(row) != extension_id);
    set.extensions.retain(|row| !is_builtin_row(row));
    write_policy(dir, &bundle)?;
    write_set(dir, &set)?;
    crate::lists::delete_list_files(dir, extension_id);
    let encoded = bundle.encode_to_vec();
    let _exposure = crate::extension::sync_extension_exposure(encoded.clone())?;
    Ok(encoded)
}

/// Replaces the choices on one installed non-builtin pack and writes both files.
///
/// Package id and surfaces already stored on the pack stay. A builtin id is refused.
///
/// # Errors
///
/// Returns [`CoreError::Extension`] with `builtin-locked` or `not-installed`.
/// Returns [`CoreError::Decode`] when `config` is not an [`ExtensionPack`].
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_extension_config(
    files_dir: String,
    extension_id: String,
    config: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    if extension_id.is_empty()
        || extension_id.starts_with(PHONE_PREFIX)
        || core_surface(&extension_id)
    {
        return Err(refused("builtin-locked"));
    }
    let incoming = ExtensionPack::decode(config.as_slice())
        .map_err(|error| decode_error("ExtensionPack", &error))?;
    let dir = Path::new(&files_dir);
    let mut bundle = read_policy(dir)?;
    if builtin_installed(&bundle, &extension_id) {
        return Err(refused("builtin-locked"));
    }
    let Some(live) = bundle
        .extensions
        .iter_mut()
        .find(|row| row_id(row) == extension_id)
    else {
        return Err(refused("not-installed"));
    };
    if live
        .manifest
        .as_ref()
        .is_some_and(|manifest| manifest.origin() == ExtensionOrigin::Builtin)
    {
        return Err(refused("builtin-locked"));
    }
    let mut pack = ExtensionPack::decode(live.config.as_slice()).unwrap_or_default();
    pack.choices = incoming.choices;
    live.config = pack.encode_to_vec();
    let stored = live.clone();
    bundle.revision += 1;
    let mut set = read_set(dir)?.unwrap_or_default();
    upsert(&mut set.extensions, stored);
    set.extensions.retain(|row| !is_builtin_row(row));
    write_policy(dir, &bundle)?;
    write_set(dir, &set)?;
    Ok(bundle.encode_to_vec())
}

/// Puts the side file back onto a bundle startup just reseeded.
///
/// A missing file leaves the bundle alone. A row whose id is already a builtin is skipped.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written, and
/// [`CoreError::Decode`] when the side file is not an [`InstalledExtensionSet`].
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn reapply_installed_extensions(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(&files_dir);
    let Some(set) = read_set(dir)? else {
        return read_policy_bytes(dir);
    };
    let mut bundle = read_policy(dir)?;
    let mut changed = false;
    for row in set.extensions {
        let Some(id) = row.manifest.as_ref().map(|manifest| manifest.id.clone()) else {
            continue;
        };
        if is_builtin_row(&row) || builtin_installed(&bundle, &id) {
            continue;
        }
        upsert(&mut bundle.extensions, row);
        changed = true;
    }
    if !changed {
        return Ok(bundle.encode_to_vec());
    }
    bundle.revision += 1;
    write_policy(dir, &bundle)?;
    Ok(bundle.encode_to_vec())
}

fn flows_after_remove(bundle: &PolicyBundle, id: &str) -> Vec<Flow> {
    let mut changed = Vec::new();
    for flow in &bundle.flows {
        let owned = flow
            .selects
            .iter()
            .filter(|selector| selector.extension_id == id)
            .count();
        if owned == 0 {
            continue;
        }
        let mut next = flow.clone();
        if owned == flow.selects.len() {
            next.enabled = false;
        } else {
            next.selects.retain(|selector| selector.extension_id != id);
        }
        changed.push(next);
    }
    changed
}

fn push_tombstone(bundle: &mut PolicyBundle, id: &str, now_unix_ms: i64) {
    let lamport = bundle
        .tombstones
        .iter()
        .map(|tomb| tomb.lamport)
        .chain(bundle.clocks.iter().map(|clock| clock.lamport))
        .max()
        .unwrap_or(0)
        + 1;
    bundle.tombstones.retain(|tomb| tomb.item_id != id);
    bundle.tombstones.push(Tombstone {
        item_id: id.to_owned(),
        kind: i32::from(ItemKind::Extension),
        lamport,
        deleted_at_unix_ms: now_unix_ms,
    });
}

const CORE_SURFACES: &[&str] = &[
    "lockin.builtin.apps",
    "lockin.builtin.web",
    "lockin.builtin.quick_settings",
    "lockin.builtin.settings_guard",
];

fn core_surface(id: &str) -> bool {
    CORE_SURFACES.contains(&id)
}

fn builtin_installed(bundle: &PolicyBundle, id: &str) -> bool {
    bundle.extensions.iter().any(|row| {
        row.manifest.as_ref().is_some_and(|manifest| {
            manifest.id == id && manifest.origin() == ExtensionOrigin::Builtin
        })
    })
}

fn is_builtin_row(row: &InstalledExtension) -> bool {
    row.manifest
        .as_ref()
        .is_some_and(|manifest| manifest.origin() == ExtensionOrigin::Builtin)
}

fn row_id(row: &InstalledExtension) -> String {
    row.manifest
        .as_ref()
        .map(|manifest| manifest.id.clone())
        .unwrap_or_default()
}

fn upsert(rows: &mut Vec<InstalledExtension>, incoming: InstalledExtension) {
    let id = row_id(&incoming);
    if let Some(slot) = rows.iter_mut().find(|row| row_id(row) == id) {
        *slot = incoming;
    } else {
        rows.push(incoming);
    }
}

fn reserve_dir(dir: &Path, id: &str) -> Result<(), CoreError> {
    if id.is_empty() || id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(refused("empty-id"));
    }
    let path = dir.join("extensions").join(id);
    fs::create_dir_all(&path).map_err(|err| store(&path, &err))?;
    Ok(())
}

fn read_policy(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = read_policy_bytes(dir)?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

fn read_policy_bytes(dir: &Path) -> Result<Vec<u8>, CoreError> {
    flow_edit::read_bundle(dir).map_err(|err| flow_err(&err))
}

fn write_policy(dir: &Path, bundle: &PolicyBundle) -> Result<(), CoreError> {
    flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map(|_| ())
        .map_err(|err| flow_err(&err))
}

fn read_set(dir: &Path) -> Result<Option<InstalledExtensionSet>, CoreError> {
    let path = dir.join(SET_NAME);
    let bytes = match fs::read(&path) {
        Ok(bytes) if !bytes.is_empty() => bytes,
        Ok(_) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(store(&path, &err)),
    };
    InstalledExtensionSet::decode(bytes.as_slice())
        .map(Some)
        .map_err(|error| decode_error("InstalledExtensionSet", &error))
}

fn write_set(dir: &Path, set: &InstalledExtensionSet) -> Result<(), CoreError> {
    let path = dir.join(SET_NAME);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| store(parent, &err))?;
    }
    fs::write(&path, set.encode_to_vec()).map_err(|err| store(&path, &err))
}

fn refused(reason: &str) -> CoreError {
    CoreError::Extension {
        reason: reason.to_owned(),
    }
}

fn store(path: &Path, err: &io::Error) -> CoreError {
    CoreError::Store {
        reason: format!("{}: {err}", path.display()),
    }
}

fn flow_err(err: &FlowEditError) -> CoreError {
    CoreError::Store {
        reason: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::GuardedSurfacePattern;
    use lockin_proto::extension::v1::{ExtensionClass, SelectorMatch, SelectorSpec};
    use lockin_proto::policy::v1::ScreenNode as ProtoNode;
    use lockin_proto::policy::v1::{Decision, EvalContext, Event, Verdict, WindowSnapshot, event};

    use crate::{evaluate, startup_bundle, window_event};

    fn dir(name: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("lockin-installed-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn user_manifest(id: &str, class: ExtensionClass, kind: &str) -> ExtensionManifest {
        ExtensionManifest {
            id: id.to_owned(),
            version: "1".to_owned(),
            display_name: id.to_owned(),
            origin: i32::from(ExtensionOrigin::User),
            extension_class: i32::from(class),
            selectors: vec![SelectorSpec {
                kind: kind.to_owned(),
                display_name: kind.to_owned(),
                r#match: i32::from(SelectorMatch::Exact),
                ..SelectorSpec::default()
            }],
            config_type: PACK_CONFIG.to_owned(),
            permissions: vec!["shown.as.text".to_owned()],
            ..ExtensionManifest::default()
        }
    }

    fn install_browser(path: &Path) -> PolicyBundle {
        let manifest = user_manifest(
            "lockin.user.browser.firefox",
            ExtensionClass::Browser,
            "page",
        );
        let pack = ExtensionPack {
            package_ids: vec!["org.mozilla.firefox".to_owned()],
            surfaces: vec![GuardedSurfacePattern {
                key: "omnibar".to_owned(),
                match_view_ids: vec!["org.mozilla.firefox:id/url_bar".to_owned()],
                ..GuardedSurfacePattern::default()
            }],
            ..ExtensionPack::default()
        };
        let bytes = install_extension(
            path.display().to_string(),
            manifest.encode_to_vec(),
            pack.encode_to_vec(),
            50,
        )
        .expect("install");
        PolicyBundle::decode(bytes.as_slice()).expect("bundle")
    }

    #[test]
    fn a_user_pack_survives_a_reseed_and_builtins_stay_out_of_the_side_file() {
        let path = dir("reseed");
        let seeded = startup_bundle(
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            1,
        );
        flow_edit::write_bundle(&path, &seeded).expect("seed");
        let installed = install_browser(&path);
        assert!(installed.revision > 1);
        let row = installed
            .extensions
            .iter()
            .find(|row| row_id(row) == "lockin.user.browser.firefox")
            .expect("pack on the bundle");
        assert!(row.enabled);
        assert_eq!(row.installed_at_unix_ms, 50);
        let set = read_set(&path).expect("side file").expect("rows");
        assert!(set.extensions.iter().all(|row| !is_builtin_row(row)));
        assert!(path.join("extensions/lockin.user.browser.firefox").is_dir());
        assert!(
            fs::read_dir(path.join("extensions/lockin.user.browser.firefox"))
                .expect("reserved dir")
                .next()
                .is_none()
        );
        flow_edit::write_bundle(&path, &seeded).expect("reseed");
        let restored = PolicyBundle::decode(
            reapply_installed_extensions(path.display().to_string())
                .expect("reapply")
                .as_slice(),
        )
        .expect("restored");
        assert!(
            restored
                .extensions
                .iter()
                .any(|row| row_id(row) == "lockin.user.browser.firefox")
        );
        let seed_bundle = PolicyBundle::decode(seeded.as_slice()).expect("seed");
        for row in &seed_bundle.extensions {
            let id = row_id(row);
            assert!(
                restored.extensions.iter().any(|item| row_id(item) == id),
                "{id}"
            );
        }
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn a_missing_side_file_leaves_the_bundle_alone() {
        let path = dir("missing");
        let seeded = startup_bundle(
            "Other".into(),
            "Other".into(),
            "com.android.settings".into(),
            1,
        );
        flow_edit::write_bundle(&path, &seeded).expect("seed");
        let after = reapply_installed_extensions(path.display().to_string()).expect("reapply");
        assert_eq!(after, seeded);
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn a_builtin_row_in_the_side_file_is_skipped() {
        let path = dir("skip-builtin");
        let seeded = startup_bundle(
            "Google".into(),
            "Pixel 9".into(),
            "com.android.settings".into(),
            1,
        );
        flow_edit::write_bundle(&path, &seeded).expect("seed");
        let seeded_bundle = PolicyBundle::decode(seeded.as_slice()).expect("seed");
        let builtin = seeded_bundle
            .extensions
            .iter()
            .find(|row| row_id(row) == "lockin.phone.pixel_9")
            .expect("skin")
            .clone();
        write_set(
            &path,
            &InstalledExtensionSet {
                extensions: vec![builtin],
            },
        )
        .expect("side file");
        let after = PolicyBundle::decode(
            reapply_installed_extensions(path.display().to_string())
                .expect("reapply")
                .as_slice(),
        )
        .expect("bundle");
        assert_eq!(
            after
                .extensions
                .iter()
                .filter(|row| row_id(row) == "lockin.phone.pixel_9")
                .count(),
            1
        );
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn install_refuses_a_builtin_origin_and_an_id_that_is_already_builtin() {
        let path = dir("refuse-install");
        let seeded = startup_bundle(
            "Other".into(),
            "Other".into(),
            "com.android.settings".into(),
            1,
        );
        flow_edit::write_bundle(&path, &seeded).expect("seed");
        let mut builtin = user_manifest("lockin.user.extra", ExtensionClass::App, "detected");
        builtin.origin = i32::from(ExtensionOrigin::Builtin);
        let origin = install_extension(
            path.display().to_string(),
            builtin.encode_to_vec(),
            ExtensionPack::default().encode_to_vec(),
            1,
        );
        assert!(
            matches!(origin, Err(CoreError::Extension { reason }) if reason == "builtin-origin")
        );
        let clash = user_manifest("lockin.builtin.apps", ExtensionClass::App, "app");
        let locked = install_extension(
            path.display().to_string(),
            clash.encode_to_vec(),
            ExtensionPack::default().encode_to_vec(),
            1,
        );
        assert!(
            matches!(locked, Err(CoreError::Extension { reason }) if reason == "builtin-locked")
        );
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn remove_disables_a_pack_only_flow_and_strips_a_mixed_one() {
        let path = dir("remove");
        flow_edit::write_bundle(
            &path,
            &startup_bundle(
                "Other".into(),
                "Other".into(),
                "com.android.settings".into(),
                1,
            ),
        )
        .expect("seed");
        install_browser(&path);
        let only = crate::flows::selector_flow(
            "only-firefox",
            "Firefox",
            "lockin.user.browser.firefox",
            "page",
            "omnibar",
            "Firefox is blocked.",
            "page",
        );
        let mut mixed = crate::flows::selector_flow(
            "mixed",
            "Mixed",
            "lockin.builtin.apps",
            "app",
            "com.instagram.android",
            "Instagram is blocked.",
            "app",
        );
        mixed
            .selects
            .push(lockin_proto::extension::v1::SelectorRef {
                extension_id: "lockin.user.browser.firefox".to_owned(),
                kind: "page".to_owned(),
                key: "omnibar".to_owned(),
                ..lockin_proto::extension::v1::SelectorRef::default()
            });
        flow_edit::apply_flow_edit(&path, &only.encode_to_vec(), false).expect("only");
        flow_edit::apply_flow_edit(&path, &mixed.encode_to_vec(), false).expect("mixed");
        let waiting = remove_extension(
            path.display().to_string(),
            "lockin.user.browser.firefox".into(),
            90,
        )
        .expect_err("challenge");
        let CoreError::Transition { reason } = waiting else {
            panic!("challenge");
        };
        let id = reason.lines().nth(1).expect("id").to_owned();
        let removed = PolicyBundle::decode(
            crate::edit::complete_edit(
                path.display().to_string(),
                id,
                String::new(),
                String::new(),
                Vec::new(),
                false,
                91,
                String::new(),
                0,
                String::new(),
                String::new(),
            )
            .expect("complete")
            .bundle
            .as_slice(),
        )
        .expect("bundle");
        assert!(
            removed
                .extensions
                .iter()
                .all(|row| row_id(row) != "lockin.user.browser.firefox")
        );
        let only_flow = removed
            .flows
            .iter()
            .find(|flow| flow.id == "only-firefox")
            .expect("kept");
        assert!(!only_flow.enabled);
        let mixed_flow = removed
            .flows
            .iter()
            .find(|flow| flow.id == "mixed")
            .expect("mixed kept");
        assert!(mixed_flow.enabled);
        assert!(
            mixed_flow
                .selects
                .iter()
                .all(|selector| selector.extension_id != "lockin.user.browser.firefox")
        );
        assert!(
            mixed_flow
                .selects
                .iter()
                .any(|selector| selector.kind == "app")
        );
        assert!(removed.tombstones.iter().any(|tomb| {
            tomb.item_id == "lockin.user.browser.firefox" && tomb.kind() == ItemKind::Extension
        }));
        let phone = remove_extension(path.display().to_string(), "lockin.phone.pixel_9".into(), 1);
        assert!(
            matches!(phone, Err(CoreError::Extension { reason }) if reason == "builtin-locked")
        );
        let apps = remove_extension(path.display().to_string(), "lockin.builtin.apps".into(), 1);
        assert!(matches!(apps, Err(CoreError::Extension { reason }) if reason == "builtin-locked"));
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn the_next_window_emits_a_hit_for_the_installed_browser_pack() {
        let path = dir("hit");
        flow_edit::write_bundle(
            &path,
            &startup_bundle(
                "Other".into(),
                "Other".into(),
                "com.android.settings".into(),
                1,
            ),
        )
        .expect("seed");
        install_browser(&path);
        let flow = crate::flows::selector_flow(
            "firefox-page",
            "Firefox",
            "lockin.user.browser.firefox",
            "page",
            "omnibar",
            "That page is blocked.",
            "page",
        );
        let written =
            flow_edit::apply_flow_edit(&path, &flow.encode_to_vec(), false).expect("flow");
        let bundle = PolicyBundle::decode(written.as_slice()).expect("with flow");
        let snapshot = WindowSnapshot {
            package_name: "org.mozilla.firefox".to_owned(),
            activity_class: "org.mozilla.firefox.Browser".to_owned(),
            nodes: vec![ProtoNode {
                view_id: "org.mozilla.firefox:id/url_bar".to_owned(),
                class_name: "android.widget.EditText".to_owned(),
                package_name: "org.mozilla.firefox".to_owned(),
                text: "https://news.example/".to_owned(),
                ..ProtoNode::default()
            }],
        };
        let event_bytes = window_event(
            bundle.encode_to_vec(),
            snapshot.encode_to_vec(),
            Vec::new(),
            2,
        )
        .expect("window");
        let event = Event::decode(event_bytes.as_slice()).expect("event");
        let event::Kind::Hit(hit) = event.kind.expect("hit") else {
            panic!("window event is a hit");
        };
        assert!(hit.selectors.iter().any(|selector| {
            selector.extension_id == "lockin.user.browser.firefox"
                && selector.kind == "page"
                && selector.key == "omnibar"
        }));
        assert!(hit.selectors.iter().all(|selector| selector.kind != "list"));
        let verdict = Verdict::decode(
            evaluate(
                bundle.encode_to_vec(),
                EvalContext::default().encode_to_vec(),
                event_bytes,
            )
            .expect("evaluate")
            .as_slice(),
        )
        .expect("verdict");
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "firefox-page");
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn exposure_clears_pack_choices() {
        let path = dir("exposure");
        let manifest = user_manifest("lockin.user.site-lists", ExtensionClass::SiteList, "list");
        let pack = ExtensionPack {
            choices: vec![lockin_proto::extension::v1::ExtensionChoice {
                key: "news".to_owned(),
                label: "News".to_owned(),
            }],
            ..ExtensionPack::default()
        };
        let bundle = install_extension(
            path.display().to_string(),
            manifest.encode_to_vec(),
            pack.encode_to_vec(),
            3,
        )
        .expect("install");
        let exposure = crate::extension::sync_extension_exposure(bundle).expect("exposure");
        let decoded = PolicyBundle::decode(exposure.as_slice()).expect("exposure bundle");
        let row = decoded
            .extensions
            .iter()
            .find(|row| row_id(row) == "lockin.user.site-lists")
            .expect("row");
        assert_eq!(row.config, Vec::<u8>::new());
        assert!(!exposure.windows(2).any(|window| window == b"news"));
        let _ = fs::remove_dir_all(&path);
    }

    #[test]
    fn apply_config_updates_choices_and_refuses_a_builtin() {
        let path = dir("config");
        flow_edit::write_bundle(
            &path,
            &startup_bundle(
                "Other".into(),
                "Other".into(),
                "com.android.settings".into(),
                1,
            ),
        )
        .expect("seed");
        install_browser(&path);
        let next = ExtensionPack {
            choices: vec![lockin_proto::extension::v1::ExtensionChoice {
                key: "games".to_owned(),
                label: "Games".to_owned(),
            }],
            package_ids: vec!["should-not-replace".to_owned()],
            ..ExtensionPack::default()
        };
        let updated = PolicyBundle::decode(
            apply_extension_config(
                path.display().to_string(),
                "lockin.user.browser.firefox".into(),
                next.encode_to_vec(),
            )
            .expect("config")
            .as_slice(),
        )
        .expect("bundle");
        let row = updated
            .extensions
            .iter()
            .find(|row| row_id(row) == "lockin.user.browser.firefox")
            .expect("pack");
        let pack = ExtensionPack::decode(row.config.as_slice()).expect("pack");
        assert_eq!(pack.choices[0].key, "games");
        assert_eq!(pack.package_ids, ["org.mozilla.firefox"]);
        let refused = apply_extension_config(
            path.display().to_string(),
            "lockin.builtin.apps".into(),
            ExtensionPack::default().encode_to_vec(),
        );
        assert!(
            matches!(refused, Err(CoreError::Extension { reason }) if reason == "builtin-locked")
        );
        let _ = fs::remove_dir_all(&path);
    }

    /// A pack written before `package_id` became `package_ids`. Field 2 keeps its
    /// number and its wire type, so this is the bytes an old store still holds.
    fn legacy_pack_config(package_id: &str) -> Vec<u8> {
        let mut bytes = vec![0x12];
        prost::encoding::encode_varint(package_id.len() as u64, &mut bytes);
        bytes.extend_from_slice(package_id.as_bytes());
        bytes
    }

    #[test]
    fn a_pack_stored_with_the_old_package_id_keeps_its_package() {
        let path = dir("legacy-package-id");
        flow_edit::write_bundle(
            &path,
            &startup_bundle(
                "Google".into(),
                "Pixel 9".into(),
                "com.android.settings".into(),
                1,
            ),
        )
        .expect("seed");
        let manifest = user_manifest(
            "lockin.user.browser.firefox",
            ExtensionClass::Browser,
            "page",
        );
        let stored = install_extension(
            path.display().to_string(),
            manifest.encode_to_vec(),
            legacy_pack_config("org.mozilla.firefox"),
            50,
        )
        .expect("install");
        let row = PolicyBundle::decode(stored.as_slice())
            .expect("bundle")
            .extensions
            .into_iter()
            .find(|row| row_id(row) == "lockin.user.browser.firefox")
            .expect("pack");
        let pack = ExtensionPack::decode(row.config.as_slice()).expect("pack");
        assert_eq!(pack.package_ids, ["org.mozilla.firefox"]);
        let set = read_set(&path).expect("side file").expect("rows");
        let side = ExtensionPack::decode(
            set.extensions
                .iter()
                .find(|row| row_id(row) == "lockin.user.browser.firefox")
                .expect("side row")
                .config
                .as_slice(),
        )
        .expect("side pack");
        assert_eq!(side.package_ids, ["org.mozilla.firefox"]);
        let _ = fs::remove_dir_all(&path);
    }
}
