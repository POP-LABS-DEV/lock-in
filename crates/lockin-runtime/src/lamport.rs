//! Automatic Lamport clock and tombstone stamping for CRDT `PolicyBundle` mutations.

use std::collections::HashMap;

use lockin_proto::builtin::v1::{AppsConfig, ContextConfig};
use lockin_proto::sync::v1::{ItemClock, ItemKind, PolicyBundle, Tombstone};
use prost::Message;

/// Clock id for which commitment level is on. Not a level id.
pub const ACTIVE_LEVEL_CLOCK_ID: &str = "lockin.active-level";

pub const SECTION_SETTINGS: &str = "lockin.section.settings";
pub const SECTION_NETWORK: &str = "lockin.section.network";
pub const SECTION_WEB: &str = "lockin.section.web";
pub const SECTION_SCREEN_WATCH: &str = "lockin.section.screen-watch";
pub const SECTION_DRIVING: &str = "lockin.section.driving";
pub const SECTION_DOWNLOAD: &str = "lockin.section.download";
pub const SECTION_BROWSERS: &str = "lockin.section.browsers";
pub const SECTION_SURFACES: &str = "lockin.section.surfaces";
pub const SECTION_CALENDAR: &str = "lockin.section.calendar";
pub const SECTION_SETTINGS_GUARD: &str = "lockin.section.settings-guard";
pub const SECTION_APP_CATALOG: &str = "lockin.section.app-catalog";
pub const SECTION_APPS: &str = "lockin.section.apps";
pub const SECTION_CONTEXT: &str = "lockin.section.context";

pub const ENTRY_PLACE: &str = "place";
pub const ENTRY_NETWORK: &str = "network";
pub const ENTRY_BLUETOOTH: &str = "bluetooth";
pub const ENTRY_ESSENTIAL: &str = "apps.essential";
pub const ENTRY_PINNED: &str = "apps.pinned";
pub const ENTRY_USER_OPEN: &str = "apps.user-open";
pub const ENTRY_DISMISSED: &str = "apps.dismissed";

/// Returns the next monotonic Lamport tick strictly greater than any existing clock or tombstone.
#[must_use]
pub fn next_lamport(bundle: &PolicyBundle) -> u64 {
    let max_clock = bundle.clocks.iter().map(|c| c.lamport).max().unwrap_or(0);
    let max_tomb = bundle
        .tombstones
        .iter()
        .map(|t| t.lamport)
        .max()
        .unwrap_or(0);
    max_clock.max(max_tomb).saturating_add(1)
}

/// Stamps or updates `ItemClock` for `(kind, item_id)` and clears any older tombstone for it.
///
/// `updated_at_unix_ms` is the trusted time of this edit. Callers pass 0 only for tests
/// that still exercise a counter-only clock.
pub fn stamp_item(
    bundle: &mut PolicyBundle,
    kind: ItemKind,
    item_id: &str,
    device_id: &str,
    updated_at_unix_ms: i64,
) {
    if item_id.is_empty() {
        return;
    }
    let tick = next_lamport(bundle);
    let kind_i32 = i32::from(kind);
    bundle
        .tombstones
        .retain(|t| !(t.kind == kind_i32 && t.item_id == item_id));
    if let Some(existing) = bundle
        .clocks
        .iter_mut()
        .find(|c| c.kind == kind_i32 && c.item_id == item_id)
    {
        existing.lamport = tick;
        existing.updated_at_unix_ms = updated_at_unix_ms;
        device_id.clone_into(&mut existing.origin_device_id);
    } else {
        bundle.clocks.push(ItemClock {
            item_id: item_id.to_owned(),
            kind: kind_i32,
            lamport: tick,
            origin_device_id: device_id.to_owned(),
            updated_at_unix_ms,
        });
    }
}

/// Records a deletion tombstone for `(kind, item_id)` so concurrent merges never resurrect it.
pub fn tombstone_item(
    bundle: &mut PolicyBundle,
    kind: ItemKind,
    item_id: &str,
    deleted_at_unix_ms: i64,
) {
    if item_id.is_empty() {
        return;
    }
    let tick = next_lamport(bundle);
    let kind_i32 = i32::from(kind);
    bundle
        .clocks
        .retain(|c| !(c.kind == kind_i32 && c.item_id == item_id));
    if let Some(existing) = bundle
        .tombstones
        .iter_mut()
        .find(|t| t.kind == kind_i32 && t.item_id == item_id)
    {
        existing.lamport = tick;
        existing.deleted_at_unix_ms = deleted_at_unix_ms;
    } else {
        bundle.tombstones.push(Tombstone {
            item_id: item_id.to_owned(),
            kind: kind_i32,
            lamport: tick,
            deleted_at_unix_ms,
        });
    }
}

/// Compares `before` and `after` across every CRDT item collection and stamps clocks/tombstones
/// on `after` for any added, modified, or deleted item.
#[allow(clippy::too_many_lines)]
pub fn stamp_bundle_diff(
    before: &PolicyBundle,
    after: &mut PolicyBundle,
    device_id: &str,
    now_unix_ms: i64,
) {
    let mut stamped: Vec<(ItemKind, String)> = Vec::new();
    let mut tombstoned: Vec<(ItemKind, String)> = Vec::new();
    collect_diff(
        ItemKind::Flow,
        &before.flows,
        &after.flows,
        |f| f.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    collect_diff(
        ItemKind::Profile,
        &before.profiles,
        &after.profiles,
        |p| p.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    collect_diff(
        ItemKind::Extension,
        &before.extensions,
        &after.extensions,
        |e| e.manifest.as_ref().map_or_default(|m| m.id.clone()),
        &mut stamped,
        &mut tombstoned,
    );
    let before_cats = before
        .categories
        .as_ref()
        .map_or(&[][..], |c| c.categories.as_slice());
    let after_cats = after
        .categories
        .as_ref()
        .map_or(&[][..], |c| c.categories.as_slice());
    collect_diff(
        ItemKind::Category,
        before_cats,
        after_cats,
        |c| c.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    collect_diff(
        ItemKind::Upstream,
        &before.upstreams,
        &after.upstreams,
        |u| u.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    collect_diff(
        ItemKind::NightPlan,
        &before.night_plans,
        &after.night_plans,
        |n| n.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    let before_levels = before
        .commitment
        .as_ref()
        .map_or(&[][..], |c| c.levels.as_slice());
    let after_levels = after
        .commitment
        .as_ref()
        .map_or(&[][..], |c| c.levels.as_slice());
    collect_diff(
        ItemKind::CommitmentLevel,
        before_levels,
        after_levels,
        |l| l.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    let before_lists = before
        .apps
        .as_ref()
        .map_or(&[][..], |a| a.app_lists.as_slice());
    let after_lists = after
        .apps
        .as_ref()
        .map_or(&[][..], |a| a.app_lists.as_slice());
    collect_diff(
        ItemKind::AppList,
        before_lists,
        after_lists,
        |l| l.id.clone(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_SETTINGS,
        before.settings.as_ref(),
        after.settings.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_NETWORK,
        before.network.as_ref(),
        after.network.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_WEB,
        before.web.as_ref(),
        after.web.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_SCREEN_WATCH,
        before.screen_watch.as_ref(),
        after.screen_watch.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_DRIVING,
        before.driving.as_ref(),
        after.driving.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_DOWNLOAD,
        before.download_protection.as_ref(),
        after.download_protection.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_BROWSERS,
        before.browsers.as_ref(),
        after.browsers.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_SURFACES,
        before.surfaces.as_ref(),
        after.surfaces.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_CALENDAR,
        before.calendar.as_ref(),
        after.calendar.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_SETTINGS_GUARD,
        before.settings_guard.as_ref(),
        after.settings_guard.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_APP_CATALOG,
        before.app_catalog.as_ref(),
        after.app_catalog.as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_APPS,
        before.apps.as_ref().map(apps_scalars).as_ref(),
        after.apps.as_ref().map(apps_scalars).as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    diff_message(
        SECTION_CONTEXT,
        before.context.as_ref().map(context_scalar).as_ref(),
        after.context.as_ref().map(context_scalar).as_ref(),
        &mut stamped,
        &mut tombstoned,
    );
    let before_places = before
        .context
        .as_ref()
        .map_or(&[][..], |context| context.places.as_slice());
    let after_places = after
        .context
        .as_ref()
        .map_or(&[][..], |context| context.places.as_slice());
    collect_diff(
        ItemKind::Entry,
        before_places,
        after_places,
        |place| format!("{ENTRY_PLACE}:{}", place.id),
        &mut stamped,
        &mut tombstoned,
    );
    let before_networks = before
        .context
        .as_ref()
        .map_or(&[][..], |context| context.networks.as_slice());
    let after_networks = after
        .context
        .as_ref()
        .map_or(&[][..], |context| context.networks.as_slice());
    collect_diff(
        ItemKind::Entry,
        before_networks,
        after_networks,
        |network| format!("{ENTRY_NETWORK}:{}", network.id),
        &mut stamped,
        &mut tombstoned,
    );
    let before_bluetooth = before
        .context
        .as_ref()
        .map_or(&[][..], |context| context.bluetooth.as_slice());
    let after_bluetooth = after
        .context
        .as_ref()
        .map_or(&[][..], |context| context.bluetooth.as_slice());
    collect_diff(
        ItemKind::Entry,
        before_bluetooth,
        after_bluetooth,
        |device| format!("{ENTRY_BLUETOOTH}:{}", device.id),
        &mut stamped,
        &mut tombstoned,
    );
    diff_ids(
        ENTRY_ESSENTIAL,
        before
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.essential_app_ids.as_slice()),
        after
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.essential_app_ids.as_slice()),
        &mut stamped,
        &mut tombstoned,
    );
    diff_ids(
        ENTRY_PINNED,
        before
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.pinned_open_app_ids.as_slice()),
        after
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.pinned_open_app_ids.as_slice()),
        &mut stamped,
        &mut tombstoned,
    );
    diff_ids(
        ENTRY_USER_OPEN,
        before
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.user_open_app_ids.as_slice()),
        after
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.user_open_app_ids.as_slice()),
        &mut stamped,
        &mut tombstoned,
    );
    diff_ids(
        ENTRY_DISMISSED,
        before
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.dismissed_open_app_ids.as_slice()),
        after
            .apps
            .as_ref()
            .map_or(&[][..], |apps| apps.dismissed_open_app_ids.as_slice()),
        &mut stamped,
        &mut tombstoned,
    );
    for (kind, id) in stamped {
        stamp_item(after, kind, &id, device_id, now_unix_ms);
    }
    for (kind, id) in tombstoned {
        tombstone_item(after, kind, &id, now_unix_ms);
    }
    let before_active = before
        .commitment
        .as_ref()
        .map_or("", |commitment| commitment.active_level_id.as_str());
    let after_active = after
        .commitment
        .as_ref()
        .map_or("", |commitment| commitment.active_level_id.as_str());
    if before_active != after_active {
        stamp_item(
            after,
            ItemKind::CommitmentLevel,
            ACTIVE_LEVEL_CLOCK_ID,
            device_id,
            now_unix_ms,
        );
    }
}

fn apps_scalars(apps: &AppsConfig) -> AppsConfig {
    let mut copy = apps.clone();
    copy.app_lists.clear();
    copy.essential_app_ids.clear();
    copy.pinned_open_app_ids.clear();
    copy.user_open_app_ids.clear();
    copy.dismissed_open_app_ids.clear();
    copy
}

fn context_scalar(context: &ContextConfig) -> ContextConfig {
    ContextConfig {
        speed_sustain_seconds: context.speed_sustain_seconds,
        ..ContextConfig::default()
    }
}

fn diff_message<T: Message>(
    id: &str,
    before: Option<&T>,
    after: Option<&T>,
    stamped: &mut Vec<(ItemKind, String)>,
    tombstoned: &mut Vec<(ItemKind, String)>,
) {
    let before_bytes = before.map_or_default(Message::encode_to_vec);
    let after_bytes = after.map_or_default(Message::encode_to_vec);
    if before_bytes == after_bytes {
        return;
    }
    if after_bytes.is_empty() {
        tombstoned.push((ItemKind::Section, id.to_owned()));
    } else {
        stamped.push((ItemKind::Section, id.to_owned()));
    }
}

fn diff_ids(
    prefix: &str,
    before: &[String],
    after: &[String],
    stamped: &mut Vec<(ItemKind, String)>,
    tombstoned: &mut Vec<(ItemKind, String)>,
) {
    let before_ids: std::collections::BTreeSet<&str> = before
        .iter()
        .filter(|id| !id.is_empty())
        .map(String::as_str)
        .collect();
    let after_ids: std::collections::BTreeSet<&str> = after
        .iter()
        .filter(|id| !id.is_empty())
        .map(String::as_str)
        .collect();
    for id in after_ids.difference(&before_ids) {
        stamped.push((ItemKind::Entry, format!("{prefix}:{id}")));
    }
    for id in before_ids.difference(&after_ids) {
        tombstoned.push((ItemKind::Entry, format!("{prefix}:{id}")));
    }
}

fn collect_diff<T: Message>(
    kind: ItemKind,
    before: &[T],
    after_items: &[T],
    id_of: impl Fn(&T) -> String,
    stamped: &mut Vec<(ItemKind, String)>,
    tombstoned: &mut Vec<(ItemKind, String)>,
) {
    let before_map: HashMap<String, Vec<u8>> = before
        .iter()
        .filter_map(|item| {
            let id = id_of(item);
            (!id.is_empty()).then(|| (id, item.encode_to_vec()))
        })
        .collect();
    let mut after_ids = Vec::new();
    for item in after_items {
        let id = id_of(item);
        if id.is_empty() {
            continue;
        }
        after_ids.push(id.clone());
        let encoded = item.encode_to_vec();
        if before_map.get(&id) != Some(&encoded) {
            stamped.push((kind, id));
        }
    }
    for old_id in before_map.keys() {
        if !after_ids.iter().any(|id| id == old_id) {
            tombstoned.push((kind, old_id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::policy::v1::Flow;

    #[test]
    fn stamps_and_tombstones_flow_diff() {
        let before = PolicyBundle {
            flows: vec![Flow {
                id: "f1".into(),
                title: "Old".into(),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        let mut after = PolicyBundle {
            flows: vec![Flow {
                id: "f2".into(),
                title: "New".into(),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        stamp_bundle_diff(&before, &mut after, "dev-a", 1234);
        assert!(
            after
                .clocks
                .iter()
                .any(|c| { c.item_id == "f2" && c.lamport >= 1 && c.updated_at_unix_ms == 1234 })
        );
        assert!(
            after
                .tombstones
                .iter()
                .any(|t| t.item_id == "f1" && t.deleted_at_unix_ms == 1234)
        );
    }

    #[test]
    fn changing_the_active_level_stamps_the_switch() {
        use lockin_proto::commitment::v1::Commitment;
        let before = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "device-lock".into(),
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        };
        let mut after = PolicyBundle {
            commitment: Some(Commitment {
                active_level_id: "off".into(),
                ..Commitment::default()
            }),
            ..PolicyBundle::default()
        };
        stamp_bundle_diff(&before, &mut after, "desktop", 50);
        let stamp = after
            .clocks
            .iter()
            .find(|clock| clock.item_id == ACTIVE_LEVEL_CLOCK_ID)
            .expect("stamp");
        assert!(stamp.lamport >= 1);
        assert_eq!(stamp.origin_device_id, "desktop");
        assert_eq!(stamp.updated_at_unix_ms, 50);
    }

    #[test]
    fn an_unchanged_body_keeps_its_edit_time() {
        let before = PolicyBundle::default();
        let mut after = PolicyBundle {
            flows: vec![Flow {
                id: "f1".into(),
                title: "Same".into(),
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        stamp_bundle_diff(&before, &mut after, "dev", 100);
        let mut again = after.clone();
        stamp_bundle_diff(&after, &mut again, "dev", 999);
        assert_eq!(again.clocks, after.clocks);
        again.flows[0].title = "Edited".into();
        stamp_bundle_diff(&after, &mut again, "dev", 999);
        let stamp = again
            .clocks
            .iter()
            .find(|clock| clock.item_id == "f1")
            .expect("stamp");
        assert_eq!(stamp.updated_at_unix_ms, 999);
    }

    #[test]
    fn reordering_an_app_id_set_does_not_stamp_it() {
        use lockin_proto::builtin::v1::AppsConfig;
        let before = PolicyBundle {
            apps: Some(AppsConfig {
                essential_app_ids: vec!["b".into(), "a".into()],
                ..AppsConfig::default()
            }),
            ..PolicyBundle::default()
        };
        let mut after = PolicyBundle {
            apps: Some(AppsConfig {
                essential_app_ids: vec!["a".into(), "b".into()],
                ..AppsConfig::default()
            }),
            ..PolicyBundle::default()
        };
        stamp_bundle_diff(&before, &mut after, "dev", 40);
        assert_eq!(after.clocks.len(), 0);
        after.apps.as_mut().expect("apps").essential_app_ids = vec!["a".into()];
        stamp_bundle_diff(&before, &mut after, "dev", 41);
        assert!(
            after.tombstones.iter().any(|tomb| {
                tomb.item_id == "apps.essential:b" && tomb.deleted_at_unix_ms == 41
            })
        );
    }
}
