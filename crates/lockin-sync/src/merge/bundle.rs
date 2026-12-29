use std::collections::HashMap;

use lockin_proto::builtin::v1::AppsConfig;
use lockin_proto::commitment::v1::{Commitment, PendingLowering};
use lockin_proto::sync::v1::{DeviceLocalOverrides, ItemClock, ItemKind, PolicyBundle};
use lockin_runtime::lamport::{
    ENTRY_DISMISSED, ENTRY_ESSENTIAL, ENTRY_PINNED, ENTRY_USER_OPEN, SECTION_APP_CATALOG,
    SECTION_APPS, SECTION_BROWSERS, SECTION_CALENDAR, SECTION_DOWNLOAD, SECTION_DRIVING,
    SECTION_NETWORK, SECTION_SCREEN_WATCH, SECTION_SETTINGS, SECTION_SETTINGS_GUARD,
    SECTION_SURFACES, SECTION_WEB,
};

use super::body::same_policy_body;
use super::clock::{
    Stamp, active_stamp, clock_map, merge_collection, merge_collection_with, stamp_set,
    strictly_newer, tomb_map,
};
use super::section::{merge_activation, merge_context, merge_ids, merge_section};

fn level_rank(commitment: &Commitment, level_id: &str) -> i32 {
    commitment
        .levels
        .iter()
        .find(|l| l.id == level_id)
        .map_or(0, |l| l.rank)
}

/// An enabled rule blocks more than a disabled one when neither save has a time.
fn flow_prefer(
    candidate: &lockin_proto::policy::v1::Flow,
    candidate_stamp: &Stamp,
    existing: &lockin_proto::policy::v1::Flow,
    existing_stamp: &Stamp,
) -> Option<bool> {
    if candidate_stamp.updated_at > 0 || existing_stamp.updated_at > 0 {
        return None;
    }
    match (candidate.enabled, existing.enabled) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// A real edit time still decides, including a later turn-off. With no edit
/// time, the higher rank stays on.
fn pick_active(
    local_active: &str,
    remote_active: &str,
    local_rank: i32,
    remote_rank: i32,
    local_stamp: &Stamp,
    remote_stamp: &Stamp,
) -> (String, Stamp) {
    if local_stamp.updated_at > 0 || remote_stamp.updated_at > 0 {
        if strictly_newer(remote_stamp, local_stamp) {
            return (remote_active.to_owned(), remote_stamp.clone());
        }
        return (local_active.to_owned(), local_stamp.clone());
    }
    if remote_rank > local_rank
        || (remote_rank == local_rank
            && !remote_active.is_empty()
            && strictly_newer(remote_stamp, local_stamp))
    {
        return (remote_active.to_owned(), remote_stamp.clone());
    }
    if !local_active.is_empty() {
        return (local_active.to_owned(), local_stamp.clone());
    }
    (remote_active.to_owned(), remote_stamp.clone())
}

/// A turn-off note stays only with the level that won, and only while that
/// level is still above the target. A note with no wait is dropped so it
/// cannot make the other device ready to turn protection off.
fn kept_pending(
    commitment: &Commitment,
    local_active: &str,
    remote_active: &str,
    local_pending: Option<&PendingLowering>,
    remote_pending: Option<&PendingLowering>,
) -> Option<PendingLowering> {
    let pending = if commitment.active_level_id == remote_active && remote_active != local_active {
        remote_pending
    } else if commitment.active_level_id == local_active && local_active != remote_active {
        local_pending
    } else {
        local_pending.or(remote_pending)
    }?;
    if pending.to_level_id.is_empty() || pending.requested_at_unix_ms == pending.eligible_at_unix_ms
    {
        return None;
    }
    let active_rank = level_rank(commitment, &commitment.active_level_id);
    let target_rank = level_rank(commitment, &pending.to_level_id);
    if active_rank <= target_rank {
        return None;
    }
    Some(pending.clone())
}

/// The later `updated_at_unix_ms` wins, including a cancel (`activate_at_unix_ms == 0`).
fn apps_scalars(apps: &AppsConfig) -> AppsConfig {
    let mut copy = apps.clone();
    copy.app_lists.clear();
    copy.essential_app_ids.clear();
    copy.pinned_open_app_ids.clear();
    copy.user_open_app_ids.clear();
    copy.dismissed_open_app_ids.clear();
    copy
}

fn pick_opt<'a, T>(
    local: Option<&'a T>,
    remote: Option<&'a T>,
    remote_wins: bool,
) -> Option<&'a T> {
    if remote_wins {
        remote.or(local)
    } else {
        local.or(remote)
    }
}

/// Deterministically merges `local` and `remote` `PolicyBundle`s without losing any fields.
///
/// The later edit time wins, including a protection turn-on and a turn-off. A locked
/// device still uploads this mix. Saving it there is a separate step that can hold a loosen.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn merge_bundles(local: &PolicyBundle, remote: &PolicyBundle) -> PolicyBundle {
    let local_clocks = clock_map(local);
    let remote_clocks = clock_map(remote);
    let local_tombs = tomb_map(local);
    let remote_tombs = tomb_map(remote);
    let mut clocks = Vec::new();
    let mut tombstones = Vec::new();

    let flows = merge_collection_with(
        ItemKind::Flow,
        &local.flows,
        &remote.flows,
        |f| f.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
        flow_prefer,
        |_, _| {},
    );
    let profiles = merge_collection(
        ItemKind::Profile,
        &local.profiles,
        &remote.profiles,
        |p| p.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    let extensions = merge_collection(
        ItemKind::Extension,
        &local.extensions,
        &remote.extensions,
        |e| {
            e.manifest
                .as_ref()
                .map_or_default(|manifest| manifest.id.clone())
        },
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    let upstreams = merge_collection(
        ItemKind::Upstream,
        &local.upstreams,
        &remote.upstreams,
        |u| u.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    let night_plans = merge_collection(
        ItemKind::NightPlan,
        &local.night_plans,
        &remote.night_plans,
        |n| n.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );

    let local_cats = local
        .categories
        .as_ref()
        .map_or(&[][..], |c| c.categories.as_slice());
    let remote_cats = remote
        .categories
        .as_ref()
        .map_or(&[][..], |c| c.categories.as_slice());
    let merged_cats = merge_collection(
        ItemKind::Category,
        local_cats,
        remote_cats,
        |c| c.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    let categories = if local.categories.is_some() || remote.categories.is_some() {
        let mut base = local
            .categories
            .clone()
            .or_else(|| remote.categories.clone())
            .unwrap_or_default();
        let local_rev = local.categories.as_ref().map_or(0, |set| set.revision);
        let remote_rev = remote.categories.as_ref().map_or(0, |set| set.revision);
        base.revision = local_rev.max(remote_rev);
        base.categories = merged_cats;
        Some(base)
    } else {
        None
    };

    let local_levels = local
        .commitment
        .as_ref()
        .map_or(&[][..], |c| c.levels.as_slice());
    let remote_levels = remote
        .commitment
        .as_ref()
        .map_or(&[][..], |c| c.levels.as_slice());
    let merged_levels = merge_collection_with(
        ItemKind::CommitmentLevel,
        local_levels,
        remote_levels,
        |l| l.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
        |_, _, _, _| None,
        crate::strict::tighten_level,
    );

    let remote_wins = remote.revision >= local.revision;
    let commitment = if local.commitment.is_some() || remote.commitment.is_some() {
        let mut c = Commitment {
            levels: merged_levels,
            ..Commitment::default()
        };
        let local_active = local
            .commitment
            .as_ref()
            .map_or("", |x| x.active_level_id.as_str());
        let remote_active = remote
            .commitment
            .as_ref()
            .map_or("", |x| x.active_level_id.as_str());
        let local_rank = level_rank(&c, local_active);
        let remote_rank = level_rank(&c, remote_active);
        let local_stamp = active_stamp(&local_clocks);
        let remote_stamp = active_stamp(&remote_clocks);
        let (active_id, winning) = pick_active(
            local_active,
            remote_active,
            local_rank,
            remote_rank,
            &local_stamp,
            &remote_stamp,
        );
        c.active_level_id = active_id;
        if stamp_set(&winning) {
            clocks.push(ItemClock {
                item_id: lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID.to_owned(),
                kind: i32::from(ItemKind::CommitmentLevel),
                lamport: winning.lamport,
                origin_device_id: winning.origin,
                updated_at_unix_ms: winning.updated_at,
            });
        }
        c.pending = kept_pending(
            &c,
            local_active,
            remote_active,
            local.commitment.as_ref().and_then(|x| x.pending.as_ref()),
            remote.commitment.as_ref().and_then(|x| x.pending.as_ref()),
        );
        c.pending_decommission = pick_opt(
            local
                .commitment
                .as_ref()
                .and_then(|x| x.pending_decommission.as_ref()),
            remote
                .commitment
                .as_ref()
                .and_then(|x| x.pending_decommission.as_ref()),
            remote_wins,
        )
        .copied();
        let activation = merge_activation(
            local
                .commitment
                .as_ref()
                .and_then(|x| x.pending_activation.as_ref()),
            remote
                .commitment
                .as_ref()
                .and_then(|x| x.pending_activation.as_ref()),
            remote_wins,
        );
        c.pending_activation = if level_rank(&c, &c.active_level_id) > 0 {
            None
        } else {
            activation
        };
        Some(c)
    } else {
        None
    };

    // Merge AppsConfig including CRDT AppListDefinition collection.
    let local_lists = local
        .apps
        .as_ref()
        .map_or(&[][..], |a| a.app_lists.as_slice());
    let remote_lists = remote
        .apps
        .as_ref()
        .map_or(&[][..], |a| a.app_lists.as_slice());
    let merged_lists = merge_collection(
        ItemKind::AppList,
        local_lists,
        remote_lists,
        |l| l.id.clone(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    let apps = if local.apps.is_some() || remote.apps.is_some() {
        let local_scalars = local.apps.as_ref().map(apps_scalars);
        let remote_scalars = remote.apps.as_ref().map(apps_scalars);
        let mut a = merge_section(
            SECTION_APPS,
            local_scalars.as_ref(),
            remote_scalars.as_ref(),
            &local_clocks,
            &remote_clocks,
            &local_tombs,
            &remote_tombs,
            &mut clocks,
            &mut tombstones,
        )
        .unwrap_or_default();
        a.app_lists = merged_lists;
        a.essential_app_ids = merge_ids(
            ENTRY_ESSENTIAL,
            local
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.essential_app_ids.as_slice()),
            remote
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.essential_app_ids.as_slice()),
            &local_clocks,
            &remote_clocks,
            &local_tombs,
            &remote_tombs,
            &mut clocks,
            &mut tombstones,
        );
        a.pinned_open_app_ids = merge_ids(
            ENTRY_PINNED,
            local
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.pinned_open_app_ids.as_slice()),
            remote
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.pinned_open_app_ids.as_slice()),
            &local_clocks,
            &remote_clocks,
            &local_tombs,
            &remote_tombs,
            &mut clocks,
            &mut tombstones,
        );
        a.user_open_app_ids = merge_ids(
            ENTRY_USER_OPEN,
            local
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.user_open_app_ids.as_slice()),
            remote
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.user_open_app_ids.as_slice()),
            &local_clocks,
            &remote_clocks,
            &local_tombs,
            &remote_tombs,
            &mut clocks,
            &mut tombstones,
        );
        a.dismissed_open_app_ids = merge_ids(
            ENTRY_DISMISSED,
            local
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.dismissed_open_app_ids.as_slice()),
            remote
                .apps
                .as_ref()
                .map_or(&[][..], |apps| apps.dismissed_open_app_ids.as_slice()),
            &local_clocks,
            &remote_clocks,
            &local_tombs,
            &remote_tombs,
            &mut clocks,
            &mut tombstones,
        );
        Some(a)
    } else {
        None
    };

    // Merge per-device overrides by per-entry lamport clock so Android & Linux never overwrite each other.
    let mut device_overrides: HashMap<String, DeviceLocalOverrides> =
        local.device_overrides.clone();
    for (dev_id, remote_ov) in &remote.device_overrides {
        let replace = device_overrides
            .get(dev_id)
            .is_none_or(|local_ov| remote_ov.lamport >= local_ov.lamport);
        if replace {
            device_overrides.insert(dev_id.clone(), remote_ov.clone());
        }
    }

    let mut merged = PolicyBundle {
        revision: 0,
        flows,
        profiles,
        commitment,
        extensions,
        categories,
        upstreams,
        night_plans,
        apps,
        device_overrides,
        ..PolicyBundle::default()
    };
    merged.screen_watch = merge_section(
        SECTION_SCREEN_WATCH,
        local.screen_watch.as_ref(),
        remote.screen_watch.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.network = merge_section(
        SECTION_NETWORK,
        local.network.as_ref(),
        remote.network.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.settings = merge_section(
        SECTION_SETTINGS,
        local.settings.as_ref(),
        remote.settings.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.browsers = merge_section(
        SECTION_BROWSERS,
        local.browsers.as_ref(),
        remote.browsers.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.app_catalog = merge_section(
        SECTION_APP_CATALOG,
        local.app_catalog.as_ref(),
        remote.app_catalog.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.web = merge_section(
        SECTION_WEB,
        local.web.as_ref(),
        remote.web.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.settings_guard = merge_section(
        SECTION_SETTINGS_GUARD,
        local.settings_guard.as_ref(),
        remote.settings_guard.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.surfaces = merge_section(
        SECTION_SURFACES,
        local.surfaces.as_ref(),
        remote.surfaces.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.context = merge_context(
        local,
        remote,
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.calendar = merge_section(
        SECTION_CALENDAR,
        local.calendar.as_ref(),
        remote.calendar.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.download_protection = merge_section(
        SECTION_DOWNLOAD,
        local.download_protection.as_ref(),
        remote.download_protection.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.driving = merge_section(
        SECTION_DRIVING,
        local.driving.as_ref(),
        remote.driving.as_ref(),
        &local_clocks,
        &remote_clocks,
        &local_tombs,
        &remote_tombs,
        &mut clocks,
        &mut tombstones,
    );
    merged.clocks = clocks;
    merged.tombstones = tombstones;

    // List order and the revision are not edits. A reorder used to look like a new
    // bundle, so each device bumped the revision and woke the other.
    merged.revision = if same_policy_body(&merged, remote) {
        remote.revision
    } else if same_policy_body(&merged, local) {
        local.revision
    } else {
        local.revision.max(remote.revision).saturating_add(1)
    };
    merged
}
