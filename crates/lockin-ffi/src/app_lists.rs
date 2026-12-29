//! Curated and custom app lists, plus OS category ingestion into `app-profiles.pb`.

use std::path::Path;

use prost::Message;

use lockin_proto::builtin::v1::{AppListDefinition, AppsConfig};
use lockin_proto::commitment::v1::{EditOp, PendingKind, edit_op};
use lockin_proto::detect::v1::{
    AppProfile, AppProfileFile, ClassificationSource, ClassificationState, Detection,
    DetectionSource,
};
use lockin_proto::sync::v1::PolicyBundle;

#[allow(unused_imports)]
pub use lockin_policy::{app_lists_for, default_curated_app_lists};

use crate::{CoreError, decode_error, flow_edit};

/// Saves an [`AppListDefinition`] onto `bundle.apps.app_lists` and records it in
/// `policy_flow_edits.pb`.
///
/// While protection is active and an enabled flow references this list, edits that
/// loosen coverage (remove packages from `app_ids`, add packages to `excluded_app_ids`,
/// disable `auto_match_enabled`, or drop `auto_category_ids`) queue a pending edit
/// challenge instead of writing immediately.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `list_bytes` is not an `AppListDefinition`.
/// Returns [`CoreError::Store`] when `id` or `title` is empty or the bundle cannot be written.
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when a loosening change waits.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn save_app_list(
    files_dir: String,
    list_bytes: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    crate::runtime::note_runtime_dir(&files_dir);
    let mut list = AppListDefinition::decode(list_bytes.as_slice())
        .map_err(|error| decode_error("AppListDefinition", &error))?;
    let trimmed_id = list.id.trim().to_owned();
    let trimmed_title = list.title.trim().to_owned();
    list.id = trimmed_id;
    list.title = trimmed_title;
    if list.id.is_empty() {
        return Err(store_err("empty_id"));
    }
    if list.title.is_empty() {
        return Err(store_err("empty_title"));
    }

    let dir = Path::new(&files_dir);
    let bundle = crate::hold::read_bundle(dir)?;
    let existing = app_lists_for(&bundle)
        .into_iter()
        .find(|item| item.id == list.id);
    if existing.as_ref().is_some_and(|item| item.builtin) {
        list.builtin = true;
    }

    if crate::flows::protection_active(bundle.commitment.as_ref())
        && app_list_referenced(&bundle, &list.id)
        && let Some(current) = existing.as_ref()
        && loosens_list(current, &list)
    {
        let draft = lockin_policy::PendingDraft {
            sentence: format!("Loosen app list {}.", list.title),
            kind: PendingKind::Loosen,
            op: EditOp {
                entity: "apps".to_owned(),
                entity_id: list.id.clone(),
                field_path: "app_list".to_owned(),
                body: Some(edit_op::Body::Replace(list.encode_to_vec())),
            },
        };
        let edit = crate::edit::queue_one(dir, draft, now_unix_ms)?;
        return Err(crate::edit::edit_challenge(&edit));
    }

    store_app_list_now(dir, list)
}

/// Deletes a custom [`AppListDefinition`] from `bundle.apps.app_lists` and `policy_flow_edits.pb`.
///
/// Built-in curated lists cannot be deleted (`CoreError::Store { reason: "builtin_list" }`).
/// While protection is active and an enabled flow references the list, deletion queues an
/// edit challenge.
///
/// # Errors
///
/// Returns [`CoreError::Store`] for `builtin_list`, `empty_id`, or IO failures.
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when deletion waits on protection.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn delete_app_list(
    files_dir: String,
    list_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    crate::runtime::note_runtime_dir(&files_dir);
    let id = list_id.trim();
    if id.is_empty() {
        return Err(store_err("empty_id"));
    }
    let dir = Path::new(&files_dir);
    let bundle = crate::hold::read_bundle(dir)?;
    let existing = app_lists_for(&bundle)
        .into_iter()
        .find(|item| item.id == id);
    if existing.as_ref().is_some_and(|item| item.builtin) {
        return Err(store_err("builtin_list"));
    }
    let in_bundle = bundle
        .apps
        .as_ref()
        .is_some_and(|apps| apps.app_lists.iter().any(|item| item.id == id));
    if !in_bundle {
        return Ok(bundle.encode_to_vec());
    }

    if crate::flows::protection_active(bundle.commitment.as_ref())
        && app_list_referenced(&bundle, id)
    {
        let title = existing
            .map(|item| item.title)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| id.to_owned());
        let draft = lockin_policy::PendingDraft {
            sentence: format!("Delete app list {title}."),
            kind: PendingKind::Loosen,
            op: EditOp {
                entity: "apps".to_owned(),
                entity_id: id.to_owned(),
                field_path: "app_list".to_owned(),
                body: Some(edit_op::Body::DeleteEntity(true)),
            },
        };
        let edit = crate::edit::queue_one(dir, draft, now_unix_ms)?;
        return Err(crate::edit::edit_challenge(&edit));
    }

    delete_app_list_now(dir, id)
}

/// Encoded [`AppProfileFile`] for the device. The app-list editor uses it to show
/// apps that joined a list by category, not only the names stored on the list.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `app-profiles.pb` is not an [`AppProfileFile`].
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_app_profiles(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let file = crate::hold::read_profiles(Path::new(&files_dir))?;
    Ok(file.encode_to_vec())
}

/// Replaces OS `ApplicationInfo.category` labels for one package in `app-profiles.pb`.
///
/// An empty `categories` list clears OS labels. Pinned categories and profiles classified
/// by Buddy, User, or Author are left alone. A later note replaces the previous OS label.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when `app-profiles.pb` cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn note_os_app_categories(
    files_dir: String,
    app_id: String,
    categories: Vec<String>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let incoming = clean_categories(categories);
    sync_os_app_categories(
        files_dir,
        vec![app_id],
        vec![incoming.join(",")],
        now_unix_ms,
    )
}

/// Replaces OS category labels for many packages in one write.
///
/// `category_ids` lines up with `app_ids`. An empty string clears that package's OS label.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the two lists differ in length, or when the profile file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_os_app_categories(
    files_dir: String,
    app_ids: Vec<String>,
    category_ids: Vec<String>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    if app_ids.len() != category_ids.len() {
        return Err(store_err("os_category_len"));
    }
    let dir = Path::new(&files_dir);
    let mut file = crate::hold::read_profiles(dir)?;
    let mut changed = false;
    for (app_id, category) in app_ids.into_iter().zip(category_ids) {
        let incoming = clean_categories(vec![category]);
        if replace_os_categories(&mut file, app_id.trim(), &incoming, now_unix_ms) {
            changed = true;
        }
    }
    if changed {
        crate::hold::write_profiles(dir, &file)?;
    }
    Ok(())
}

fn clean_categories(categories: Vec<String>) -> Vec<String> {
    let mut incoming = Vec::new();
    for category in categories {
        for part in category.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !incoming.contains(&trimmed.to_owned()) {
                incoming.push(trimmed.to_owned());
            }
        }
    }
    incoming
}

/// Returns whether `file` changed. Buddy, user, and author profiles are skipped.
fn replace_os_categories(
    file: &mut AppProfileFile,
    app_id: &str,
    incoming: &[String],
    now_unix_ms: i64,
) -> bool {
    if app_id.is_empty() {
        return false;
    }
    if let Some(index) = file
        .profiles
        .iter()
        .position(|profile| profile.app_id == app_id)
    {
        let pinned = !file.profiles[index].pinned_category_ids.is_empty();
        let protected = pinned
            || matches!(
                ClassificationSource::try_from(file.profiles[index].source),
                Ok(ClassificationSource::Buddy
                    | ClassificationSource::User
                    | ClassificationSource::Author)
            );
        if protected {
            return false;
        }
        let previous = file.profiles[index].categories.clone();
        let mut next: Vec<Detection> = previous
            .iter()
            .filter(|detection| detection.model_id != "os_category")
            .cloned()
            .collect();
        for category in incoming {
            if !next
                .iter()
                .any(|detection| detection.category_id == *category)
            {
                next.push(os_detection(category.clone()));
            }
        }
        if next.is_empty() {
            file.profiles.remove(index);
            return true;
        }
        if next == previous {
            return false;
        }
        let profile = &mut file.profiles[index];
        profile.categories = next;
        if profile.source == 0 {
            profile.source = i32::from(ClassificationSource::OnDevice);
        }
        if profile.state == 0
            || profile.state == i32::from(ClassificationState::Unclassified)
            || profile.state == i32::from(ClassificationState::Learning)
        {
            profile.state = i32::from(ClassificationState::Settled);
        }
        if profile.first_seen_unix_ms == 0 {
            profile.first_seen_unix_ms = now_unix_ms;
        }
        profile.updated_at_unix_ms = now_unix_ms;
        true
    } else if incoming.is_empty() {
        false
    } else {
        file.profiles.push(AppProfile {
            app_id: app_id.to_owned(),
            categories: incoming.iter().cloned().map(os_detection).collect(),
            state: i32::from(ClassificationState::Settled),
            source: i32::from(ClassificationSource::OnDevice),
            first_seen_unix_ms: now_unix_ms,
            updated_at_unix_ms: now_unix_ms,
            ..AppProfile::default()
        });
        true
    }
}

pub(crate) fn apply_app_list_op(dir: &Path, op: &EditOp) -> Result<Vec<u8>, CoreError> {
    match op.body.as_ref() {
        Some(edit_op::Body::Replace(bytes)) => {
            let list = AppListDefinition::decode(bytes.as_slice())
                .map_err(|error| decode_error("AppListDefinition", &error))?;
            store_app_list_now(dir, list)
        }
        Some(edit_op::Body::DeleteEntity(true)) => delete_app_list_now(dir, &op.entity_id),
        _ => flow_edit::read_bundle(dir).map_err(|err| store_err(&err.to_string())),
    }
}

fn os_detection(category_id: String) -> Detection {
    Detection {
        category_id,
        confidence: 1.0,
        source: i32::from(DetectionSource::AppTraits),
        model_id: "os_category".to_owned(),
        ..Detection::default()
    }
}

fn app_list_referenced(bundle: &PolicyBundle, list_id: &str) -> bool {
    bundle.flows.iter().any(|flow| {
        flow.enabled
            && flow
                .selects
                .iter()
                .any(|selector| selector.kind == "app_list" && selector.key == list_id)
    })
}

fn loosens_list(current: &AppListDefinition, proposed: &AppListDefinition) -> bool {
    let removes_app = current
        .app_ids
        .iter()
        .any(|pkg| !proposed.app_ids.contains(pkg));
    let adds_exclusion = proposed
        .excluded_app_ids
        .iter()
        .any(|pkg| !current.excluded_app_ids.contains(pkg));
    let disables_auto = current.auto_match_enabled && !proposed.auto_match_enabled;
    let removes_auto_category = current.auto_match_enabled
        && proposed.auto_match_enabled
        && current
            .auto_category_ids
            .iter()
            .any(|cat| !proposed.auto_category_ids.contains(cat));
    removes_app || adds_exclusion || disables_auto || removes_auto_category
}

fn store_app_list_now(dir: &Path, list: AppListDefinition) -> Result<Vec<u8>, CoreError> {
    let mut bundle = crate::hold::read_bundle(dir)?;
    let apps = bundle.apps.get_or_insert_with(AppsConfig::default);
    upsert_app_list(&mut apps.app_lists, list.clone());
    bundle.revision = bundle.revision.saturating_add(1);
    let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map_err(|err| store_err(&err.to_string()))?;
    crate::bundle_edit::record(dir, |edits| {
        let apps = edits.apps.get_or_insert_with(AppsConfig::default);
        upsert_app_list(&mut apps.app_lists, list);
    })?;
    Ok(encoded)
}

fn delete_app_list_now(dir: &Path, list_id: &str) -> Result<Vec<u8>, CoreError> {
    let mut bundle = crate::hold::read_bundle(dir)?;
    if let Some(apps) = bundle.apps.as_mut() {
        apps.app_lists.retain(|item| item.id != list_id);
    }
    bundle.revision = bundle.revision.saturating_add(1);
    let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map_err(|err| store_err(&err.to_string()))?;
    crate::bundle_edit::record(dir, |edits| {
        if let Some(apps) = edits.apps.as_mut() {
            apps.app_lists.retain(|item| item.id != list_id);
        }
    })?;
    Ok(encoded)
}

fn upsert_app_list(lists: &mut Vec<AppListDefinition>, list: AppListDefinition) {
    match lists.iter_mut().find(|item| item.id == list.id) {
        Some(existing) => *existing = list,
        None => lists.push(list),
    }
}

fn store_err(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{
        BlockAction, Decision, EvalContext, Event, Flow, HitSource, ResponseLadder, ResponseStep,
        SelectorHit, Verdict, event, response_step,
    };

    const NOW: i64 = 1_700_000_000_000;

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!(
            "lockin-applists-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn seed_locked(path: &str, flow: Option<Flow>) {
        let bundle = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device-lock".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device-lock".to_owned(),
                    rank: 1,
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            flows: flow.into_iter().collect(),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(path), &bundle.encode_to_vec()).unwrap();
    }

    fn list_flow(list_id: &str) -> Flow {
        Flow {
            id: format!("flow-{list_id}"),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app_list".to_owned(),
                key: list_id.to_owned(),
                ..SelectorRef::default()
            }],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    node_id: "block".to_owned(),
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }
    }

    #[test]
    fn save_and_delete_app_lists_enforce_builtin_and_protection_rules() {
        let path = dir("crud");
        seed_locked(&path, Some(list_flow("social")));

        // Empty id / title rejected.
        let empty = AppListDefinition {
            id: String::new(),
            title: "Bad".to_owned(),
            ..AppListDefinition::default()
        };
        assert!(save_app_list(path.clone(), empty.encode_to_vec(), NOW).is_err());

        // Builtin cannot be deleted.
        let err = delete_app_list(path.clone(), "social".to_owned(), NOW).unwrap_err();
        assert!(matches!(err, CoreError::Store { reason } if reason == "builtin_list"));

        // Loosening a referenced builtin list while protected triggers EDIT_CHALLENGE.
        let mut social = default_curated_app_lists()
            .into_iter()
            .find(|l| l.id == "social")
            .unwrap();
        social.app_ids.retain(|id| id != "com.instagram.android");
        let err = save_app_list(path.clone(), social.encode_to_vec(), NOW).unwrap_err();
        let CoreError::Transition { reason } = err else {
            panic!("expected challenge, got {err:?}");
        };
        assert!(reason.contains("EDIT_CHALLENGE"));
        let edit_id = reason.lines().nth(1).unwrap().to_owned();

        // Completing the edit writes the updated list.
        let done = crate::edit::complete_edit(
            path.clone(),
            edit_id,
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW + 1,
            String::new(),
            0,
            String::new(),
            String::new(),
        )
        .unwrap();
        assert_eq!(done.challenge_id.len(), 0);
        let saved = PolicyBundle::decode(done.bundle.as_slice()).unwrap();
        let saved_social = saved
            .apps
            .as_ref()
            .unwrap()
            .app_lists
            .iter()
            .find(|l| l.id == "social")
            .unwrap();
        assert!(
            !saved_social
                .app_ids
                .contains(&"com.instagram.android".to_owned())
        );

        // Adding a custom list and referencing it queues challenge on delete.
        let custom = AppListDefinition {
            id: "work-distract".to_owned(),
            title: "Work Distractions".to_owned(),
            app_ids: vec!["com.example.distract".to_owned()],
            ..AppListDefinition::default()
        };
        save_app_list(path.clone(), custom.encode_to_vec(), NOW + 2).unwrap();
        flow_edit::apply_flow_edit(
            Path::new(&path),
            &list_flow("work-distract").encode_to_vec(),
            false,
        )
        .unwrap();
        let del_err =
            delete_app_list(path.clone(), "work-distract".to_owned(), NOW + 3).unwrap_err();
        let CoreError::Transition { reason } = del_err else {
            panic!("expected challenge");
        };
        let del_id = reason.lines().nth(1).unwrap().to_owned();
        let after_del = crate::edit::complete_edit(
            path.clone(),
            del_id,
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW + 4,
            String::new(),
            0,
            String::new(),
            String::new(),
        )
        .unwrap();
        let after_bundle = PolicyBundle::decode(after_del.bundle.as_slice()).unwrap();
        assert!(
            !after_bundle
                .apps
                .unwrap()
                .app_lists
                .iter()
                .any(|l| l.id == "work-distract")
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn os_categories_enrich_events_and_preserve_buddy_or_user_labels() {
        let path = dir("os-cats");
        let dir_path = Path::new(&path);
        flow_edit::write_bundle(
            dir_path,
            &PolicyBundle {
                flows: vec![list_flow("games")],
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
        )
        .unwrap();

        note_os_app_categories(
            path.clone(),
            "com.example.game".to_owned(),
            vec!["games".to_owned()],
            NOW,
        )
        .unwrap();

        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: "com.example.game".to_owned(),
                source: HitSource::Foreground.into(),
                selectors: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: "com.example.game".to_owned(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let enriched =
            crate::hold::with_app_categories(path.clone(), event.encode_to_vec()).unwrap();
        let decoded = Event::decode(enriched.as_slice()).unwrap();
        let Some(event::Kind::Hit(hit)) = decoded.kind.as_ref() else {
            panic!("expected hit");
        };
        assert!(
            hit.selectors
                .iter()
                .any(|s| s.kind == "category" && s.key == "games")
        );
        assert!(
            hit.selectors
                .iter()
                .any(|s| s.kind == "app_list" && s.key == "games")
        );

        let bundle_bytes = flow_edit::read_bundle(dir_path).unwrap();
        let verdict_bytes = crate::evaluate(
            bundle_bytes,
            EvalContext::default().encode_to_vec(),
            enriched,
        )
        .unwrap();
        let verdict = Verdict::decode(verdict_bytes.as_slice()).unwrap();
        assert_eq!(verdict.decision(), Decision::Block);

        // User-pinned classification is not overwritten by OS categories.
        crate::hold::apply_app_classification(
            path.clone(),
            "com.example.pinned".to_owned(),
            vec!["productivity".to_owned()],
            false,
            NOW,
            Vec::new(),
        )
        .unwrap();
        let mut profiles = crate::hold::read_profiles(dir_path).unwrap();
        profiles
            .profiles
            .iter_mut()
            .find(|p| p.app_id == "com.example.pinned")
            .unwrap()
            .source = i32::from(ClassificationSource::Buddy);
        crate::hold::write_profiles(dir_path, &profiles).unwrap();

        note_os_app_categories(
            path.clone(),
            "com.example.pinned".to_owned(),
            vec!["games".to_owned()],
            NOW + 100,
        )
        .unwrap();
        let reloaded = crate::hold::read_profiles(dir_path).unwrap();
        let pinned = reloaded
            .profiles
            .iter()
            .find(|p| p.app_id == "com.example.pinned")
            .unwrap();
        assert_eq!(pinned.source, i32::from(ClassificationSource::Buddy));
        assert!(!pinned.categories.iter().any(|c| c.category_id == "games"));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn read_app_profiles_returns_the_stored_file() {
        let path = dir("read-profiles");
        note_os_app_categories(
            path.clone(),
            "com.discord".to_owned(),
            vec!["communication".to_owned()],
            NOW,
        )
        .unwrap();
        let file =
            AppProfileFile::decode(read_app_profiles(path.clone()).unwrap().as_slice()).unwrap();
        let profile = file
            .profiles
            .iter()
            .find(|profile| profile.app_id == "com.discord")
            .unwrap();
        assert!(
            profile
                .categories
                .iter()
                .any(|detection| detection.category_id == "communication")
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_os_entertainment_label_stays_off_shortform() {
        let path = dir("audio-clear");
        let dir_path = Path::new(&path);
        let buds = "com.google.android.apps.wearables.maestro.companion";
        flow_edit::write_bundle(
            dir_path,
            &PolicyBundle {
                flows: vec![list_flow("shortform-video")],
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
        )
        .unwrap();

        note_os_app_categories(
            path.clone(),
            buds.to_owned(),
            vec!["entertainment".to_owned()],
            NOW,
        )
        .unwrap();
        // Shortform is a named-package list. Android's entertainment bucket does not join it.
        let open = verdict_for(&path, buds);
        assert_eq!(open.decision(), Decision::Allow);
        assert_ne!(open.flow_id, "flow-shortform-video");

        sync_os_app_categories(
            path.clone(),
            vec![buds.to_owned()],
            vec![String::new()],
            NOW + 1,
        )
        .unwrap();
        let stored = crate::hold::read_profiles(dir_path).unwrap();
        assert!(stored.profiles.iter().all(|profile| profile.app_id != buds));
        assert_eq!(verdict_for(&path, buds).decision(), Decision::Allow);

        note_os_app_categories(
            path.clone(),
            buds.to_owned(),
            vec!["entertainment".to_owned()],
            NOW,
        )
        .unwrap();
        note_os_app_categories(
            path.clone(),
            buds.to_owned(),
            vec!["tools".to_owned()],
            NOW + 2,
        )
        .unwrap();
        let relabeled = crate::hold::read_profiles(dir_path).unwrap();
        let profile = relabeled
            .profiles
            .iter()
            .find(|profile| profile.app_id == buds)
            .unwrap();
        assert!(
            profile
                .categories
                .iter()
                .all(|detection| detection.category_id != "entertainment")
        );
        assert!(
            profile
                .categories
                .iter()
                .any(|detection| detection.category_id == "tools")
        );
        assert_eq!(verdict_for(&path, buds).decision(), Decision::Allow);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn verdict_for(path: &str, app_id: &str) -> Verdict {
        let event = Event {
            at_unix_ms: NOW,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: app_id.to_owned(),
                source: HitSource::Foreground.into(),
                selectors: vec![SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: app_id.to_owned(),
                    ..SelectorRef::default()
                }],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let enriched =
            crate::hold::with_app_categories(path.to_owned(), event.encode_to_vec()).unwrap();
        let bundle_bytes = flow_edit::read_bundle(Path::new(path)).unwrap();
        let verdict_bytes = crate::evaluate(
            bundle_bytes,
            EvalContext::default().encode_to_vec(),
            enriched,
        )
        .unwrap();
        Verdict::decode(verdict_bytes.as_slice()).unwrap()
    }

    #[test]
    fn saved_app_lists_and_strike_policy_survive_reapply() {
        let path = dir("reapply");
        let dir_path = Path::new(&path);
        let custom = AppListDefinition {
            id: "custom-list".to_owned(),
            title: "Custom".to_owned(),
            app_ids: vec!["com.example.a".to_owned()],
            ..AppListDefinition::default()
        };
        save_app_list(path.clone(), custom.encode_to_vec(), NOW).unwrap();
        let strike_policy = lockin_proto::builtin::v1::PackageStrikePolicy {
            enabled: true,
            max_strikes: 3,
            suspend_minutes: 30,
            count_screen_blocks: true,
            os_suspend: true,
            ..Default::default()
        };
        crate::runtime::save_strike_policy(path.clone(), strike_policy.encode_to_vec(), NOW)
            .unwrap();

        // Simulate startup overwrite with pinned open apps preserved.
        let startup = PolicyBundle {
            apps: Some(AppsConfig {
                pinned_open_app_ids: vec!["dev.lockin.v2".to_owned()],
                ..AppsConfig::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir_path, &startup.encode_to_vec()).unwrap();
        let restored =
            PolicyBundle::decode(flow_edit::reapply_flow_edits(dir_path).unwrap().as_slice())
                .unwrap();
        let apps = restored.apps.unwrap();
        assert_eq!(apps.pinned_open_app_ids, vec!["dev.lockin.v2".to_owned()]);
        assert!(apps.app_lists.iter().any(|l| l.id == "custom-list"));
        let policy = apps.strike_policy.unwrap();
        assert!(policy.enabled);
        assert_eq!(policy.max_strikes, 3);
        let _ = std::fs::remove_dir_all(&path);
    }
}
