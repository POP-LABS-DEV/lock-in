use super::*;
use lockin_proto::builtin::v1::{
    CalendarConfig, DownloadProtectionConfig, DrivingConfig, WebConfig,
};
use lockin_proto::commitment::v1::{
    BarrierStack, Commitment, CommitmentLevel, PendingActivation, PendingLowering,
};
use lockin_proto::detect::v1::ScreenWatchPolicy;
use lockin_proto::network::v1::NetworkPolicy;
use lockin_proto::policy::v1::Flow;
use lockin_proto::settings::v1::LockinSettings;
use lockin_proto::sync::v1::{ItemClock, ItemKind, PolicyBundle, Tombstone};
use prost::Message;

fn flow(id: &str) -> Flow {
    Flow {
        id: id.to_owned(),
        ..Flow::default()
    }
}

fn level(id: &str, rank: i32) -> CommitmentLevel {
    CommitmentLevel {
        id: id.to_owned(),
        rank,
        ..CommitmentLevel::default()
    }
}

fn bundle(active: &str, activation: Option<PendingActivation>, revision: i64) -> PolicyBundle {
    PolicyBundle {
        revision,
        commitment: Some(Commitment {
            active_level_id: active.to_owned(),
            levels: vec![level("off", 0), level("device-lock", 1)],
            pending_activation: activation,
            ..Commitment::default()
        }),
        ..PolicyBundle::default()
    }
}

fn schedule(at: i64, updated: i64) -> PendingActivation {
    PendingActivation {
        activate_at_unix_ms: at,
        unlock: Some(BarrierStack::default()),
        lower_delay_minutes: 5,
        updated_at_unix_ms: updated,
    }
}

#[test]
fn a_newer_cancel_beats_an_older_schedule() {
    let local = bundle("off", Some(schedule(9_000, 10)), 1);
    let remote = bundle(
        "off",
        Some(PendingActivation {
            activate_at_unix_ms: 0,
            updated_at_unix_ms: 20,
            ..PendingActivation::default()
        }),
        2,
    );
    let merged = merge_bundles(&local, &remote);
    let pending = merged
        .commitment
        .expect("commitment")
        .pending_activation
        .expect("tombstone");
    assert_eq!(pending.activate_at_unix_ms, 0);
    assert_eq!(pending.updated_at_unix_ms, 20);
}

#[test]
fn an_on_level_drops_the_schedule() {
    let mut local = bundle("device-lock", None, 3);
    let mut remote = bundle("off", Some(schedule(9_000, 99)), 4);
    let kind = i32::from(ItemKind::CommitmentLevel);
    let id = lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID.to_owned();
    local.clocks.push(ItemClock {
        item_id: id.clone(),
        kind,
        lamport: 1,
        origin_device_id: "phone".into(),
        updated_at_unix_ms: 200,
    });
    remote.clocks.push(ItemClock {
        item_id: id,
        kind,
        lamport: 9,
        origin_device_id: "desktop".into(),
        updated_at_unix_ms: 100,
    });
    let merged = merge_bundles(&local, &remote);
    let commitment = merged.commitment.expect("commitment");
    assert_eq!(commitment.active_level_id, "device-lock");
    assert!(commitment.pending_activation.is_none());
}

#[test]
fn an_unstamped_off_loses_to_a_stricter_on() {
    let mut local = bundle("device-lock", None, 4);
    let mut remote = bundle("off", None, 9);
    let kind = i32::from(ItemKind::CommitmentLevel);
    let id = lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID.to_owned();
    local.clocks.push(ItemClock {
        item_id: id.clone(),
        kind,
        lamport: 3,
        origin_device_id: "phone".into(),
        updated_at_unix_ms: 0,
    });
    remote.clocks.push(ItemClock {
        item_id: id,
        kind,
        lamport: 310,
        origin_device_id: "desktop".into(),
        updated_at_unix_ms: 0,
    });
    remote.commitment.as_mut().expect("commitment").pending = Some(PendingLowering {
        to_level_id: "off".into(),
        requested_at_unix_ms: 1_796_790_589_418,
        eligible_at_unix_ms: 1_796_790_589_418,
    });
    let merged = merge_bundles(&local, &remote);
    let commitment = merged.commitment.expect("commitment");
    assert_eq!(commitment.active_level_id, "device-lock");
    assert!(commitment.pending.is_none());
    assert_eq!(
        merged
            .clocks
            .iter()
            .find(|clock| clock.item_id == lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID)
            .expect("stamp")
            .lamport,
        3
    );
}

#[test]
fn a_real_later_off_still_beats_an_older_on() {
    let mut local = bundle("device-lock", None, 4);
    let mut remote = bundle("off", None, 2);
    let kind = i32::from(ItemKind::CommitmentLevel);
    let id = lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID.to_owned();
    local.clocks.push(ItemClock {
        item_id: id.clone(),
        kind,
        lamport: 9,
        origin_device_id: "phone".into(),
        updated_at_unix_ms: 100,
    });
    remote.clocks.push(ItemClock {
        item_id: id,
        kind,
        lamport: 1,
        origin_device_id: "desktop".into(),
        updated_at_unix_ms: 200,
    });
    let merged = merge_bundles(&local, &remote);
    assert_eq!(
        merged.commitment.expect("commitment").active_level_id,
        "off"
    );
}

#[test]
fn an_unstamped_enabled_rule_beats_a_higher_counter_that_is_off() {
    let mut local = PolicyBundle {
        flows: vec![Flow {
            id: "rule".into(),
            enabled: true,
            title: "Phone".into(),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    local.clocks.push(ItemClock {
        item_id: "rule".into(),
        kind: i32::from(ItemKind::Flow),
        lamport: 1,
        origin_device_id: "phone".into(),
        updated_at_unix_ms: 0,
    });
    let mut remote = PolicyBundle {
        flows: vec![Flow {
            id: "rule".into(),
            enabled: false,
            title: "Desktop".into(),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    };
    remote.clocks.push(ItemClock {
        item_id: "rule".into(),
        kind: i32::from(ItemKind::Flow),
        lamport: 40,
        origin_device_id: "desktop".into(),
        updated_at_unix_ms: 0,
    });
    let merged = merge_bundles(&local, &remote);
    let flow = merged
        .flows
        .iter()
        .find(|flow| flow.id == "rule")
        .expect("rule");
    assert!(flow.enabled);
    assert_eq!(flow.title, "Phone");
}

#[test]
fn unstamped_levels_keep_every_shield_that_is_on() {
    use lockin_proto::commitment::v1::{AndroidProtections, Protections};
    let mut local = bundle("device-lock", None, 1);
    local.commitment.as_mut().expect("commitment").levels[1].protections = Some(Protections {
        android: Some(AndroidProtections {
            prevent_uninstall: true,
            ..AndroidProtections::default()
        }),
        ..Protections::default()
    });
    local.clocks.push(ItemClock {
        item_id: "device-lock".into(),
        kind: i32::from(ItemKind::CommitmentLevel),
        lamport: 2,
        origin_device_id: "phone".into(),
        updated_at_unix_ms: 0,
    });
    let mut remote = bundle("off", None, 8);
    remote.commitment.as_mut().expect("commitment").levels[1].protections = Some(Protections {
        android: Some(AndroidProtections {
            lock_date_time: true,
            ..AndroidProtections::default()
        }),
        ..Protections::default()
    });
    remote.clocks.push(ItemClock {
        item_id: "device-lock".into(),
        kind: i32::from(ItemKind::CommitmentLevel),
        lamport: 80,
        origin_device_id: "desktop".into(),
        updated_at_unix_ms: 0,
    });
    let merged = merge_bundles(&local, &remote);
    let level = merged
        .commitment
        .expect("commitment")
        .levels
        .into_iter()
        .find(|level| level.id == "device-lock")
        .expect("level");
    let android = level
        .protections
        .expect("protections")
        .android
        .expect("android");
    assert!(android.prevent_uninstall);
    assert!(android.lock_date_time);
}

#[test]
fn merging_a_bundle_with_itself_keeps_its_revision() {
    let mut local = bundle("off", None, 8);
    local.flows = vec![flow("b"), flow("a")];
    let merged = merge_bundles(&local, &local);
    assert_eq!(merged.revision, 8);
    assert!(same_policy_body(&merged, &local));
    let again = merge_bundles(&merged, &merged);
    assert_eq!(again.revision, 8);
}

#[test]
fn flow_order_alone_does_not_bump_the_revision() {
    let mut local = bundle("off", None, 3);
    local.flows = vec![flow("b"), flow("a")];
    let mut remote = bundle("off", None, 9);
    remote.flows = vec![flow("a"), flow("b")];
    let merged = merge_bundles(&local, &remote);
    assert_eq!(merged.revision, 9);
    assert!(same_policy_body(&merged, &local));
}

fn clock(kind: ItemKind, id: &str, lamport: u64, origin: &str, at: i64) -> ItemClock {
    ItemClock {
        item_id: id.to_owned(),
        kind: i32::from(kind),
        lamport,
        origin_device_id: origin.to_owned(),
        updated_at_unix_ms: at,
    }
}

#[test]
fn different_rules_from_each_side_both_survive() {
    let mut local = bundle("off", None, 1);
    local.flows = vec![flow("phone-rule")];
    local
        .clocks
        .push(clock(ItemKind::Flow, "phone-rule", 1, "phone", 100));
    let mut remote = bundle("off", None, 2);
    remote.flows = vec![flow("desktop-rule")];
    remote
        .clocks
        .push(clock(ItemKind::Flow, "desktop-rule", 1, "desktop", 90));
    let merged = merge_bundles(&local, &remote);
    let mut ids: Vec<_> = merged.flows.iter().map(|item| item.id.clone()).collect();
    ids.sort();
    assert_eq!(
        ids,
        vec!["desktop-rule".to_owned(), "phone-rule".to_owned()]
    );
}

#[test]
fn the_newer_edit_time_wins_the_same_rule() {
    let mut local = bundle("off", None, 1);
    let mut phone = flow("rule");
    phone.title = "Phone".into();
    local.flows = vec![phone];
    local
        .clocks
        .push(clock(ItemKind::Flow, "rule", 1, "phone", 500));
    let mut remote = bundle("off", None, 2);
    let mut desktop = flow("rule");
    desktop.title = "Desktop".into();
    remote.flows = vec![desktop];
    remote
        .clocks
        .push(clock(ItemKind::Flow, "rule", 90, "desktop", 400));
    let merged = merge_bundles(&local, &remote);
    assert_eq!(merged.flows[0].title, "Phone");
}

#[test]
fn a_real_edit_time_beats_a_counter_only_stamp() {
    let mut local = bundle("device-lock", None, 1);
    local.clocks.push(clock(
        ItemKind::CommitmentLevel,
        lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID,
        2,
        "phone",
        9_000,
    ));
    let mut remote = bundle("off", None, 8);
    remote.clocks.push(clock(
        ItemKind::CommitmentLevel,
        lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID,
        310,
        "desktop",
        0,
    ));
    let merged = merge_bundles(&local, &remote);
    assert_eq!(
        merged.commitment.expect("commitment").active_level_id,
        "device-lock"
    );
    let mut older_on = bundle("device-lock", None, 1);
    older_on.clocks.push(clock(
        ItemKind::CommitmentLevel,
        lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID,
        2,
        "phone",
        100,
    ));
    let mut newer_off = bundle("off", None, 2);
    newer_off.clocks.push(clock(
        ItemKind::CommitmentLevel,
        lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID,
        1,
        "desktop",
        200,
    ));
    let off = merge_bundles(&older_on, &newer_off);
    assert_eq!(off.commitment.expect("commitment").active_level_id, "off");
}

#[test]
fn a_newer_delete_drops_an_item_and_a_newer_edit_brings_it_back() {
    let mut local = bundle("off", None, 1);
    local.flows = vec![flow("rule")];
    local
        .clocks
        .push(clock(ItemKind::Flow, "rule", 3, "phone", 100));
    let mut remote = bundle("off", None, 2);
    remote.tombstones.push(Tombstone {
        item_id: "rule".into(),
        kind: i32::from(ItemKind::Flow),
        lamport: 4,
        deleted_at_unix_ms: 200,
    });
    let deleted = merge_bundles(&local, &remote);
    assert_eq!(deleted.flows.len(), 0);
    let mut edited = bundle("off", None, 3);
    let mut revived = flow("rule");
    revived.title = "Back".into();
    edited.flows = vec![revived];
    edited
        .clocks
        .push(clock(ItemKind::Flow, "rule", 1, "phone", 300));
    let restored = merge_bundles(&edited, &deleted);
    assert_eq!(restored.flows[0].title, "Back");
}

#[test]
fn places_and_app_ids_keep_independent_adds() {
    use lockin_proto::builtin::v1::{AppsConfig, ContextConfig, Place};
    let mut local = bundle("off", None, 1);
    local.context = Some(ContextConfig {
        places: vec![Place {
            id: "home".into(),
            name: "Home".into(),
            ..Place::default()
        }],
        ..ContextConfig::default()
    });
    local.apps = Some(AppsConfig {
        essential_app_ids: vec!["dialer".into()],
        ..AppsConfig::default()
    });
    local
        .clocks
        .push(clock(ItemKind::Entry, "place:home", 1, "phone", 10));
    local.clocks.push(clock(
        ItemKind::Entry,
        "apps.essential:dialer",
        1,
        "phone",
        10,
    ));
    let mut remote = bundle("off", None, 2);
    remote.context = Some(ContextConfig {
        places: vec![Place {
            id: "work".into(),
            name: "Work".into(),
            ..Place::default()
        }],
        ..ContextConfig::default()
    });
    remote.apps = Some(AppsConfig {
        essential_app_ids: vec!["browser".into()],
        ..AppsConfig::default()
    });
    remote
        .clocks
        .push(clock(ItemKind::Entry, "place:work", 1, "desktop", 11));
    remote.clocks.push(clock(
        ItemKind::Entry,
        "apps.essential:browser",
        1,
        "desktop",
        11,
    ));
    let merged = merge_bundles(&local, &remote);
    let mut places: Vec<_> = merged
        .context
        .expect("context")
        .places
        .into_iter()
        .map(|place| place.id)
        .collect();
    places.sort();
    assert_eq!(places, vec!["home".to_owned(), "work".to_owned()]);
    assert_eq!(
        merged.apps.expect("apps").essential_app_ids,
        vec!["browser".to_owned(), "dialer".to_owned()]
    );
}

fn greater_encoded<T: Clone + Message>(left: &T, right: &T) -> (T, T) {
    if left.encode_to_vec() > right.encode_to_vec() {
        (left.clone(), right.clone())
    } else {
        (right.clone(), left.clone())
    }
}

fn encoded_winner<T: Clone + Message>(left: &T, right: &T) -> T {
    greater_encoded(left, right).0
}

#[test]
fn a_newer_settings_stamp_wins() {
    let phone = LockinSettings {
        retention_days: 7,
        ..LockinSettings::default()
    };
    let desktop = LockinSettings {
        retention_days: 30,
        ..LockinSettings::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.settings = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_SETTINGS,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.settings = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_SETTINGS,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).settings.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).settings.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_settings_keep_the_greater_encoded_bytes() {
    let phone = LockinSettings {
        retention_days: 7,
        ..LockinSettings::default()
    };
    let desktop = LockinSettings {
        retention_days: 30,
        ..LockinSettings::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.settings = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.settings = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).settings.as_ref(),
        Some(&winner)
    );

    local.settings = Some(desktop);
    remote.settings = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).settings.as_ref(),
        Some(&winner)
    );
}

#[test]
fn a_newer_network_stamp_wins() {
    let phone = NetworkPolicy {
        active_upstream_id: "phone-up".into(),
        ..NetworkPolicy::default()
    };
    let desktop = NetworkPolicy {
        active_upstream_id: "desktop-up".into(),
        ..NetworkPolicy::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.network = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_NETWORK,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.network = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_NETWORK,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).network.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).network.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_network_keep_the_greater_encoded_bytes() {
    let phone = NetworkPolicy {
        active_upstream_id: "phone-up".into(),
        ..NetworkPolicy::default()
    };
    let desktop = NetworkPolicy {
        active_upstream_id: "desktop-up".into(),
        ..NetworkPolicy::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.network = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.network = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).network.as_ref(),
        Some(&winner)
    );

    local.network = Some(desktop);
    remote.network = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).network.as_ref(),
        Some(&winner)
    );
}

#[test]
fn a_newer_web_stamp_wins() {
    let phone = WebConfig {
        read_webview_urls: true,
        ..WebConfig::default()
    };
    let desktop = WebConfig {
        force_safe_search: true,
        ..WebConfig::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.web = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_WEB,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.web = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_WEB,
        1,
        "desktop",
        200,
    ));
    assert_eq!(merge_bundles(&older, &newer).web.as_ref(), Some(&lesser));
    assert_eq!(merge_bundles(&newer, &older).web.as_ref(), Some(&lesser));
}

#[test]
fn unstamped_web_keep_the_greater_encoded_bytes() {
    let phone = WebConfig {
        read_webview_urls: true,
        ..WebConfig::default()
    };
    let desktop = WebConfig {
        force_safe_search: true,
        ..WebConfig::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.web = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.web = Some(desktop.clone());
    assert_eq!(merge_bundles(&local, &remote).web.as_ref(), Some(&winner));

    local.web = Some(desktop);
    remote.web = Some(phone);
    assert_eq!(merge_bundles(&local, &remote).web.as_ref(), Some(&winner));
}

#[test]
fn a_newer_screen_watch_stamp_wins() {
    let phone = ScreenWatchPolicy {
        enabled: true,
        settle_ms: 100,
        ..ScreenWatchPolicy::default()
    };
    let desktop = ScreenWatchPolicy {
        enabled: true,
        settle_ms: 400,
        ..ScreenWatchPolicy::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.screen_watch = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_SCREEN_WATCH,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.screen_watch = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_SCREEN_WATCH,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).screen_watch.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).screen_watch.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_screen_watch_keep_the_greater_encoded_bytes() {
    let phone = ScreenWatchPolicy {
        enabled: true,
        settle_ms: 100,
        ..ScreenWatchPolicy::default()
    };
    let desktop = ScreenWatchPolicy {
        enabled: true,
        settle_ms: 400,
        ..ScreenWatchPolicy::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.screen_watch = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.screen_watch = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).screen_watch.as_ref(),
        Some(&winner)
    );

    local.screen_watch = Some(desktop);
    remote.screen_watch = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).screen_watch.as_ref(),
        Some(&winner)
    );
}

#[test]
fn a_newer_calendar_stamp_wins() {
    let phone = CalendarConfig {
        actuals_calendar_id: "phone-cal".into(),
        ..CalendarConfig::default()
    };
    let desktop = CalendarConfig {
        actuals_calendar_id: "desktop-cal".into(),
        ..CalendarConfig::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.calendar = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_CALENDAR,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.calendar = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_CALENDAR,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).calendar.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).calendar.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_calendar_keep_the_greater_encoded_bytes() {
    let phone = CalendarConfig {
        actuals_calendar_id: "phone-cal".into(),
        ..CalendarConfig::default()
    };
    let desktop = CalendarConfig {
        actuals_calendar_id: "desktop-cal".into(),
        ..CalendarConfig::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.calendar = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.calendar = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).calendar.as_ref(),
        Some(&winner)
    );

    local.calendar = Some(desktop);
    remote.calendar = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).calendar.as_ref(),
        Some(&winner)
    );
}

#[test]
fn a_newer_download_stamp_wins() {
    let phone = DownloadProtectionConfig {
        grace_seconds: 10,
        ..DownloadProtectionConfig::default()
    };
    let desktop = DownloadProtectionConfig {
        grace_seconds: 45,
        ..DownloadProtectionConfig::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.download_protection = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_DOWNLOAD,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.download_protection = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_DOWNLOAD,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).download_protection.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).download_protection.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_download_keep_the_greater_encoded_bytes() {
    let phone = DownloadProtectionConfig {
        grace_seconds: 10,
        ..DownloadProtectionConfig::default()
    };
    let desktop = DownloadProtectionConfig {
        grace_seconds: 45,
        ..DownloadProtectionConfig::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.download_protection = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.download_protection = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).download_protection.as_ref(),
        Some(&winner)
    );

    local.download_protection = Some(desktop);
    remote.download_protection = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).download_protection.as_ref(),
        Some(&winner)
    );
}

#[test]
fn a_newer_driving_stamp_wins() {
    let phone = DrivingConfig {
        cap_kmh: 90,
        ..DrivingConfig::default()
    };
    let desktop = DrivingConfig {
        cap_kmh: 110,
        ..DrivingConfig::default()
    };
    let (greater, lesser) = greater_encoded(&phone, &desktop);
    assert!(greater.encode_to_vec() > lesser.encode_to_vec());

    let mut older = bundle("off", None, 1);
    older.driving = Some(greater);
    older.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_DRIVING,
        9,
        "phone",
        100,
    ));
    let mut newer = bundle("off", None, 2);
    newer.driving = Some(lesser.clone());
    newer.clocks.push(clock(
        ItemKind::Section,
        lockin_runtime::lamport::SECTION_DRIVING,
        1,
        "desktop",
        200,
    ));
    assert_eq!(
        merge_bundles(&older, &newer).driving.as_ref(),
        Some(&lesser)
    );
    assert_eq!(
        merge_bundles(&newer, &older).driving.as_ref(),
        Some(&lesser)
    );
}

#[test]
fn unstamped_driving_keep_the_greater_encoded_bytes() {
    let phone = DrivingConfig {
        cap_kmh: 90,
        ..DrivingConfig::default()
    };
    let desktop = DrivingConfig {
        cap_kmh: 110,
        ..DrivingConfig::default()
    };
    assert_ne!(phone.encode_to_vec(), desktop.encode_to_vec());
    let winner = encoded_winner(&phone, &desktop);

    let mut local = bundle("off", None, 1);
    local.driving = Some(phone.clone());
    let mut remote = bundle("off", None, 2);
    remote.driving = Some(desktop.clone());
    assert_eq!(
        merge_bundles(&local, &remote).driving.as_ref(),
        Some(&winner)
    );

    local.driving = Some(desktop);
    remote.driving = Some(phone);
    assert_eq!(
        merge_bundles(&local, &remote).driving.as_ref(),
        Some(&winner)
    );
}
