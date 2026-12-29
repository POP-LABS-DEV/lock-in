//! Profile, settings, and web config edits on the bundle file.
//!
//! Each edit is also recorded in `policy_flow_edits.pb`, so the startup seed can put it
//! back beside the saved flows.

use std::path::Path;

use prost::Message;

use lockin_proto::builtin::v1::WebConfig;
use lockin_proto::policy::v1::Profile;
use lockin_proto::settings::v1::LockinSettings;
use lockin_proto::sync::v1::PolicyBundle;

use crate::flow_edit::{self, FlowEditError};
use crate::{CoreError, decode_error};

/// Merges one encoded [`Profile`] into the bundle file and returns that bundle.
///
/// The same id is replaced. `remove` drops it, and is refused while a flow still names it,
/// because those flows would never run again.
///
/// While protection is above Off, turning the profile off, narrowing when it is on, or
/// moving auto-off earlier waits on the same edit challenge as a loosening flow. That
/// change is not written. A tighter or neutral field is written now.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `profile` is not a profile.
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when a weakening field waits,
/// or with `edit_pending` when a challenge is already queued.
/// Returns [`CoreError::Store`] with `empty_id` or `profile_has_rules`, or when the file
/// cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_profile(
    files_dir: String,
    profile: Vec<u8>,
    remove: bool,
) -> Result<Vec<u8>, CoreError> {
    let incoming =
        Profile::decode(profile.as_slice()).map_err(|error| decode_error("Profile", &error))?;
    if incoming.id.is_empty() {
        return Err(refused("empty_id"));
    }
    let dir = Path::new(&files_dir);
    let mut bundle = read(dir)?;
    if remove {
        if bundle
            .flows
            .iter()
            .any(|flow| flow.profile_id == incoming.id)
        {
            return Err(refused("profile_has_rules"));
        }
        return store_profile(dir, &mut bundle, &incoming, true);
    }
    let current = bundle
        .profiles
        .iter()
        .find(|item| item.id == incoming.id)
        .cloned();
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    let classified = lockin_policy::Classified::for_profile(current.as_ref(), incoming, gated);
    let written = classified.written;
    if let Some(draft) = classified.pending.into_iter().next() {
        let edit = crate::edit::queue_one(dir, draft, unix_now_ms())?;
        store_profile(dir, &mut bundle, &written, false)?;
        return Err(crate::edit::edit_challenge(&edit));
    }
    store_profile(dir, &mut bundle, &written, false)
}

fn store_profile(
    dir: &Path,
    bundle: &mut PolicyBundle,
    profile: &Profile,
    remove: bool,
) -> Result<Vec<u8>, CoreError> {
    put_profile(&mut bundle.profiles, profile, remove);
    bundle.revision += 1;
    let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map_err(|err| store_error(&err))?;
    let saved = profile.clone();
    record(dir, |edits| {
        put_profile(&mut edits.profiles, &saved, remove);
    })?;
    Ok(encoded)
}

fn unix_now_ms() -> i64 {
    let Ok(elapsed) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return 0;
    };
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

/// Replaces the bundle settings with one encoded [`LockinSettings`] and returns that bundle.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `settings` is not settings.
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_settings(files_dir: String, settings: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let incoming = LockinSettings::decode(settings.as_slice())
        .map_err(|error| decode_error("LockinSettings", &error))?;
    let dir = Path::new(&files_dir);
    let mut bundle = read(dir)?;
    bundle.settings = Some(incoming.clone());
    bundle.revision += 1;
    let encoded = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(|err| store_error(&err))?;
    record(dir, |edits| edits.settings = Some(incoming))?;
    Ok(encoded)
}

/// Replaces the bundle's web config with one encoded [`WebConfig`] and returns that bundle.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `config` is not a web config.
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when protection is above Off
/// and this save turns `require_extension` off, or adds a host a site list still blocks.
/// Turning the extension requirement off is not written. A new list allow waits, and a
/// host taken off that allow is written now.
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_web_config(
    files_dir: String,
    config: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut incoming =
        WebConfig::decode(config.as_slice()).map_err(|error| decode_error("WebConfig", &error))?;
    crate::list_allows::normalize_web_list_allows(&mut incoming);
    let dir = Path::new(&files_dir);
    let bundle = read(dir)?;
    let current = bundle.web.clone().unwrap_or_default();
    let gated = crate::flows::protection_active(bundle.commitment.as_ref());
    if current.require_extension && !incoming.require_extension && gated {
        let edit = crate::edit::queue_one(
            dir,
            lockin_policy::pending_require_extension_off(),
            now_unix_ms,
        )?;
        return Err(crate::edit::edit_challenge(&edit));
    }
    let additions = crate::list_allows::added_list_allows(&current, &incoming);
    if !additions.lists.is_empty() && gated {
        if crate::edit::has_blocking_pending(dir, Some(&bundle)) {
            return Err(crate::protection::refused("edit_pending"));
        }
        let tightened = crate::list_allows::without_added_allows(&current, &incoming, &additions);
        if tightened != current {
            store_web(dir, &tightened)?;
        }
        let edit = crate::edit::queue_one(
            dir,
            lockin_policy::pending_list_allows(&additions),
            now_unix_ms,
        )?;
        return Err(crate::edit::edit_challenge(&edit));
    }
    store_web(dir, &incoming)
}

/// Unions queued list allows into the saved web config.
pub(crate) fn merge_saved_list_allows(
    dir: &Path,
    additions: &WebConfig,
) -> Result<Vec<u8>, CoreError> {
    let bundle = read(dir)?;
    let mut web = bundle.web.unwrap_or_default();
    crate::list_allows::merge_list_allows(&mut web, additions);
    store_web(dir, &web)
}

/// Writes `require_extension` on the saved web config. The queued loosen uses this.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be written.
pub(crate) fn set_require_extension(dir: &Path, value: bool) -> Result<Vec<u8>, CoreError> {
    let bundle = read(dir)?;
    let mut web = bundle.web.unwrap_or_default();
    web.require_extension = value;
    store_web(dir, &web)
}

pub(crate) fn load_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    read(dir)
}

fn store_web(dir: &Path, config: &WebConfig) -> Result<Vec<u8>, CoreError> {
    crate::lists::note_site_list_dir(dir.to_string_lossy().into_owned());
    let mut bundle = read(dir)?;
    bundle.web = Some(config.clone());
    flow_edit::strip_core_surfaces(&mut bundle);
    bundle.revision += 1;
    let encoded = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(|err| store_error(&err))?;
    let saved = config.clone();
    record(dir, |edits| {
        edits.web = Some(saved);
        flow_edit::strip_core_surfaces(edits);
    })?;
    crate::lists::retain_indexes(dir, config);
    Ok(encoded)
}

/// Applies `change` to the saved-edits copy and writes it back.
pub(crate) fn record(dir: &Path, change: impl FnOnce(&mut PolicyBundle)) -> Result<(), CoreError> {
    let bytes = flow_edit::read_edits(dir).map_err(|err| store_error(&err))?;
    let mut edits = flow_edit::parse_edits(&bytes);
    change(&mut edits);
    flow_edit::write_edits(dir, &edits.encode_to_vec()).map_err(|err| store_error(&err))
}

fn put_profile(profiles: &mut Vec<Profile>, incoming: &Profile, remove: bool) {
    let index = profiles.iter().position(|item| item.id == incoming.id);
    match (index, remove) {
        (Some(index), true) => {
            profiles.remove(index);
        }
        (Some(index), false) => profiles[index].clone_from(incoming),
        (None, false) => profiles.push(incoming.clone()),
        (None, true) => {}
    }
}

fn read(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = flow_edit::read_bundle(dir).map_err(|err| store_error(&err))?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

fn refused(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

fn store_error(error: &FlowEditError) -> CoreError {
    refused(&error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::builtin::v1::{LinkBrowserChoice, LinkOpen, LinkPrivateChoice};
    use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};
    use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
    use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension};
    use lockin_proto::night::v1::NightPlan;
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::settings::v1::NotificationSettings;

    fn temp(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lockin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir.to_str().expect("utf8").to_owned()
    }

    fn profile(id: &str, title: &str) -> Profile {
        Profile {
            id: id.to_owned(),
            title: title.to_owned(),
            enabled: true,
            ..Profile::default()
        }
    }

    fn decode(bytes: &[u8]) -> PolicyBundle {
        PolicyBundle::decode(bytes).expect("bundle")
    }

    #[test]
    fn a_profile_is_added_replaced_and_removed() {
        let path = temp("profile-edit");
        let added = apply_profile(path.clone(), profile("p1", "Study").encode_to_vec(), false)
            .expect("add");
        assert_eq!(decode(&added).profiles[0].title, "Study");
        let renamed = apply_profile(path.clone(), profile("p1", "Exams").encode_to_vec(), false)
            .expect("replace");
        let bundle = decode(&renamed);
        assert_eq!(bundle.profiles.len(), 1);
        assert_eq!(bundle.profiles[0].title, "Exams");
        let removed =
            apply_profile(path.clone(), profile("p1", "").encode_to_vec(), true).expect("remove");
        assert_eq!(decode(&removed).profiles.len(), 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_profile_with_rules_is_not_removed() {
        let path = temp("profile-rules");
        apply_profile(path.clone(), profile("p1", "Work").encode_to_vec(), false).expect("add");
        let flow = Flow {
            id: "rule-1".to_owned(),
            profile_id: "p1".to_owned(),
            ..Flow::default()
        };
        flow_edit::apply_flow_edit(Path::new(&path), &flow.encode_to_vec(), false).expect("flow");
        let refused = apply_profile(path.clone(), profile("p1", "").encode_to_vec(), true);
        assert!(
            matches!(refused, Err(CoreError::Store { reason }) if reason == "profile_has_rules")
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_empty_profile_id_is_refused() {
        let path = temp("profile-empty");
        let refused = apply_profile(path.clone(), profile("", "x").encode_to_vec(), false);
        assert!(matches!(refused, Err(CoreError::Store { reason }) if reason == "empty_id"));
        let _ = std::fs::remove_dir_all(&path);
    }

    fn seed_locked(name: &str, profile: Profile) -> String {
        let path = temp(name);
        let bundle = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device".to_owned(),
                    rank: 1,
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            profiles: vec![profile],
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        path
    }

    fn monday(start: i32, end: i32) -> WeeklyWindow {
        WeeklyWindow {
            days: vec![DayOfWeek::Monday.into()],
            start_minute: start,
            end_minute: end,
            all_day: false,
        }
    }

    #[test]
    fn disabling_a_profile_waits_while_protection_is_on() {
        let path = seed_locked("profile-off", profile("p1", "Study"));
        let mut off = profile("p1", "Study");
        off.enabled = false;
        off.title = "Exams".to_owned();
        let refused = apply_profile(path.clone(), off.encode_to_vec(), false);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        assert!(reason.contains("EDIT_CHALLENGE"));
        assert!(reason.contains("Turn this profile off."));
        let saved = decode(&flow_edit::read_bundle(Path::new(&path)).expect("read"));
        assert!(saved.profiles[0].enabled);
        assert_eq!(saved.profiles[0].title, "Exams");

        let open = temp("profile-off-rank");
        flow_edit::write_bundle(
            Path::new(&open),
            &PolicyBundle {
                profiles: vec![profile("p1", "Study")],
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
        )
        .expect("seed");
        let mut off = profile("p1", "Study");
        off.enabled = false;
        apply_profile(open.clone(), off.encode_to_vec(), false).expect("save");
        let saved = decode(&flow_edit::read_bundle(Path::new(&open)).expect("read"));
        assert!(!saved.profiles[0].enabled);
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::remove_dir_all(&open);
    }

    #[test]
    fn narrowing_a_profile_schedule_or_auto_off_waits() {
        let path = seed_locked("profile-narrow", profile("p1", "Study"));
        let mut narrow = profile("p1", "Study");
        narrow.active = vec![monday(9 * 60, 12 * 60)];
        let refused = apply_profile(path.clone(), narrow.encode_to_vec(), false);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        assert!(reason.contains("Narrow when this profile is on."));
        let saved = decode(&flow_edit::read_bundle(Path::new(&path)).expect("read"));
        assert_eq!(saved.profiles[0].active, Vec::new());

        let mut sooner = profile("p1", "Study");
        sooner.auto_off_at_unix_ms = 50;
        let refused = apply_profile(path.clone(), sooner.encode_to_vec(), false);
        assert!(
            matches!(refused, Err(CoreError::Transition { reason }) if reason.contains("edit_pending"))
        );
        let _ = std::fs::remove_dir_all(&path);

        let path = seed_locked("profile-auto-off", profile("p1", "Study"));
        let mut sooner = profile("p1", "Study");
        sooner.auto_off_at_unix_ms = 50;
        let refused = apply_profile(path.clone(), sooner.encode_to_vec(), false);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        assert!(reason.contains("Turn this profile off sooner."));
        let saved = decode(&flow_edit::read_bundle(Path::new(&path)).expect("read"));
        assert_eq!(saved.profiles[0].auto_off_at_unix_ms, 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_tighter_profile_edit_is_stored_while_protection_is_on() {
        let mut current = profile("p1", "Study");
        current.active = vec![monday(9 * 60, 12 * 60)];
        current.auto_off_at_unix_ms = 50;
        let path = seed_locked("profile-tighter", current);
        let mut wider = profile("p1", "Exams");
        wider.active = vec![monday(9 * 60, 17 * 60)];
        wider.auto_off_at_unix_ms = 0;
        apply_profile(path.clone(), wider.encode_to_vec(), false).expect("save");
        let saved = decode(&flow_edit::read_bundle(Path::new(&path)).expect("read"));
        assert_eq!(saved.profiles[0].title, "Exams");
        assert_eq!(saved.profiles[0].active[0].end_minute, 17 * 60);
        assert_eq!(saved.profiles[0].auto_off_at_unix_ms, 0);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn saved_edits_survive_a_startup_seed() {
        let path = temp("profile-reseed");
        let dir = Path::new(&path);
        apply_profile(path.clone(), profile("p1", "Study").encode_to_vec(), false).expect("add");
        let settings = LockinSettings {
            day_starts_minute: 240,
            notifications: Some(NotificationSettings {
                quota_warning_minutes: vec![5],
                ..NotificationSettings::default()
            }),
            ..LockinSettings::default()
        };
        apply_settings(path.clone(), settings.encode_to_vec()).expect("settings");
        let plan = NightPlan {
            id: "night".to_owned(),
            enabled: true,
            ..NightPlan::default()
        };
        crate::bundle_store::apply_night_plan(path.clone(), plan.encode_to_vec()).expect("night");
        flow_edit::write_bundle(dir, &PolicyBundle::default().encode_to_vec()).expect("seed");
        let restored = decode(&flow_edit::reapply_flow_edits(dir).expect("reapply"));
        assert_eq!(restored.profiles[0].title, "Study");
        assert_eq!(restored.night_plans[0].id, "night");
        assert_eq!(restored.settings.expect("settings").day_starts_minute, 240);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_web_config_survives_the_startup_seed() {
        let path = temp("web-config-reseed");
        let dir = Path::new(&path);
        let firefox = "org.mozilla.firefox";
        flow_edit::write_bundle(dir, &PolicyBundle::default().encode_to_vec()).expect("seed");
        let config = WebConfig {
            read_webview_urls: true,
            link_open: Some(LinkOpen {
                browser: i32::from(LinkBrowserChoice::Fixed),
                browser_app_id: firefox.to_owned(),
                private_browsing: i32::from(LinkPrivateChoice::On),
            }),
            ..WebConfig::default()
        };
        apply_web_config(path.clone(), config.encode_to_vec(), 0).expect("save");
        let skin = other_ext("lockin.phone.pixel_9", vec![7]);
        flow_edit::write_bundle(
            dir,
            &PolicyBundle {
                extensions: vec![skin],
                web: Some(WebConfig {
                    read_webview_urls: false,
                    ..WebConfig::default()
                }),
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
        )
        .expect("overwrite");
        let restored = decode(&flow_edit::reapply_flow_edits(dir).expect("reapply"));
        let decoded = restored.web.as_ref().expect("web");
        assert!(decoded.read_webview_urls);
        let open = decoded.link_open.as_ref().expect("open");
        assert_eq!(open.browser(), LinkBrowserChoice::Fixed);
        assert_eq!(open.browser_app_id, firefox);
        assert_eq!(open.private_browsing(), LinkPrivateChoice::On);
        assert!(restored.extensions.iter().all(|row| {
            row.manifest
                .as_ref()
                .is_none_or(|manifest| manifest.id != "lockin.builtin.web")
        }));
        assert_eq!(find_ext(&restored, "lockin.phone.pixel_9").config, vec![7]);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_cleared_webview_flag_survives_the_startup_seed() {
        let path = temp("web-config-clear");
        let dir = Path::new(&path);
        flow_edit::write_bundle(dir, &PolicyBundle::default().encode_to_vec()).expect("seed");
        apply_web_config(path.clone(), WebConfig::default().encode_to_vec(), 0).expect("save");
        flow_edit::write_bundle(
            dir,
            &PolicyBundle {
                web: Some(WebConfig {
                    read_webview_urls: true,
                    ..WebConfig::default()
                }),
                ..PolicyBundle::default()
            }
            .encode_to_vec(),
        )
        .expect("overwrite");
        let restored = decode(&flow_edit::reapply_flow_edits(dir).expect("reapply"));
        let config = restored.web.as_ref().expect("web");
        assert!(!config.read_webview_urls);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn turning_require_extension_off_waits_while_protection_is_on() {
        let path = temp("require-off");
        let dir = Path::new(&path);
        let locked = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device".to_owned(),
                    rank: 1,
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            web: Some(WebConfig {
                require_extension: true,
                read_webview_urls: true,
                ..WebConfig::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir, &locked.encode_to_vec()).expect("seed");
        let off = WebConfig {
            read_webview_urls: true,
            ..WebConfig::default()
        };
        let refused = apply_web_config(path.clone(), off.encode_to_vec(), 10);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        assert!(reason.contains("EDIT_CHALLENGE"));
        let kept = decode(&flow_edit::read_bundle(dir).expect("read"));
        assert!(kept.web.expect("web").require_extension);

        let open = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "off".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "off".to_owned(),
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            web: Some(WebConfig {
                require_extension: true,
                ..WebConfig::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(dir, &open.encode_to_vec()).expect("off");
        apply_web_config(path.clone(), WebConfig::default().encode_to_vec(), 11).expect("save");
        let saved = decode(&flow_edit::read_bundle(dir).expect("read"));
        assert!(!saved.web.expect("web").require_extension);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_list_allow_writes_now_when_protection_is_off_and_waits_when_it_is_on() {
        use lockin_proto::builtin::v1::BlocklistSubscription;
        use lockin_proto::commitment::v1::edit_op::Body;

        let allow = WebConfig {
            lists: vec![BlocklistSubscription {
                id: "porn".to_owned(),
                title: "Adult".to_owned(),
                allowed_hosts: vec!["https://www.thp.ca/MYCHART/Authentication".to_owned()],
                ..BlocklistSubscription::default()
            }],
            ..WebConfig::default()
        };

        let off = temp("list-allow-off");
        let off_dir = Path::new(&off);
        flow_edit::write_bundle(off_dir, &PolicyBundle::default().encode_to_vec()).expect("seed");
        apply_web_config(off.clone(), allow.encode_to_vec(), 10).expect("save");
        let saved = decode(&flow_edit::read_bundle(off_dir).expect("read"));
        assert_eq!(
            saved.web.expect("web").lists[0].allowed_hosts,
            vec!["thp.ca".to_owned()]
        );
        let _ = std::fs::remove_dir_all(&off);

        let on = temp("list-allow-on");
        let on_dir = Path::new(&on);
        let locked = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device".to_owned(),
                levels: vec![CommitmentLevel {
                    id: "device".to_owned(),
                    rank: 1,
                    ..CommitmentLevel::default()
                }],
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(on_dir, &locked.encode_to_vec()).expect("seed");
        let refused = apply_web_config(on.clone(), allow.encode_to_vec(), 11);
        let Err(CoreError::Transition { reason }) = refused else {
            panic!("expected a challenge");
        };
        assert!(reason.contains("EDIT_CHALLENGE"));
        assert!(reason.contains("thp.ca"));
        let kept = decode(&flow_edit::read_bundle(on_dir).expect("read"));
        assert!(kept.web.is_none_or(|web| web.lists.is_empty()));
        let pending = crate::edit::load_pending(on_dir);
        let op = pending.edits[0].op.clone().expect("op");
        let Body::Replace(bytes) = op.body.expect("body") else {
            panic!("list allow is a replace");
        };
        let queued = WebConfig::decode(bytes.as_slice()).expect("config");
        merge_saved_list_allows(on_dir, &queued).expect("apply");
        let applied = decode(&flow_edit::read_bundle(on_dir).expect("read"));
        assert_eq!(
            applied.web.expect("web").lists[0].allowed_hosts,
            vec!["thp.ca".to_owned()]
        );
        let _ = std::fs::remove_dir_all(&on);
    }

    #[test]
    fn a_web_config_is_stored_without_an_extension() {
        let path = temp("web-config-core");
        apply_web_config(path.clone(), WebConfig::default().encode_to_vec(), 0).expect("save");
        let saved = decode(&flow_edit::read_bundle(Path::new(&path)).expect("read"));
        assert!(saved.web.is_some());
        assert_eq!(saved.extensions, []);
        let _ = std::fs::remove_dir_all(&path);
    }

    fn other_ext(id: &str, config: Vec<u8>) -> InstalledExtension {
        InstalledExtension {
            enabled: true,
            manifest: Some(ExtensionManifest {
                id: id.to_owned(),
                ..ExtensionManifest::default()
            }),
            config,
            ..InstalledExtension::default()
        }
    }

    fn find_ext<'a>(bundle: &'a PolicyBundle, id: &str) -> &'a InstalledExtension {
        bundle
            .extensions
            .iter()
            .find(|item| {
                item.manifest
                    .as_ref()
                    .is_some_and(|manifest| manifest.id == id)
            })
            .expect("extension")
    }
}
