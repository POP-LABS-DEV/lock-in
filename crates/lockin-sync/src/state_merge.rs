//! Unified Accountability State CRDTs: Buddy Vault (+ LBS1 writer), Cross-Device Pass/Grant/Lockout
//! Runtime State, Prayer Snapshots, and Usage Rollups.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use lockin_proto::buddy::v1::PartnershipStatus;
use lockin_proto::commitment::v1::Grant;
use lockin_proto::common::v1::{Value, value};
use lockin_proto::extension::v1::SignalValue;
use lockin_proto::policy::v1::{Lockout, PackageStrike};
use lockin_proto::sync::v1::{
    BuddyLinkTombstone, DeviceAppInventory, DeviceNightPassUsage, SyncedAccountProfile,
    SyncedAppEntry, SyncedBuddyLink, SyncedBuddyVault, SyncedDeviceApps, SyncedRuntimeState,
};

use crate::prayer_expiry::{lychnikon_deadline, still_current};

/// Maximum synced avatar size in bytes (48 KiB).
pub const SYNCED_AVATAR_MAX: usize = 48 * 1024;

/// One launcher icon in the shared inventory. Larger PNGs are dropped, not scaled here.
pub const SYNCED_ICON_MAX: usize = 12 * 1024;

/// All icons on one device, within the state sync pad.
pub const SYNCED_ICON_BUDGET: usize = 1536 * 1024;

/// Drops launcher icons that are too large for the encrypted `device_apps` blob.
///
/// Icons over [`SYNCED_ICON_MAX`] are cleared first. If the rest still exceed
/// [`SYNCED_ICON_BUDGET`], the largest remaining icons are cleared until the
/// inventory fits. App ids and labels stay.
pub fn fit_synced_icons(apps: &mut [SyncedAppEntry]) {
    for app in apps.iter_mut() {
        if app.icon.len() > SYNCED_ICON_MAX {
            app.icon.clear();
        }
    }
    let mut total: usize = apps.iter().map(|app| app.icon.len()).sum();
    if total <= SYNCED_ICON_BUDGET {
        return;
    }
    let mut order: Vec<usize> = (0..apps.len()).collect();
    order.sort_by(|&left, &right| {
        apps[right]
            .icon
            .len()
            .cmp(&apps[left].icon.len())
            .then(left.cmp(&right))
    });
    for index in order {
        if total <= SYNCED_ICON_BUDGET {
            break;
        }
        total -= apps[index].icon.len();
        apps[index].icon.clear();
    }
}

pub const LYCHNIKON_EXTENSION_ID: &str = "lock-in.extension.chrisalexanderpop.lychnikon";

pub use lockin_runtime::usage_rollup::{combined_usage_counters, merge_day_usage};

/// Merges two `SyncedBuddyVault`s by Lamport clock and partnership tombstones.
#[must_use]
pub fn merge_buddy_vault(local: &SyncedBuddyVault, remote: &SyncedBuddyVault) -> SyncedBuddyVault {
    let mut links: BTreeMap<String, SyncedBuddyLink> = BTreeMap::new();
    for link in local.links.iter().chain(remote.links.iter()) {
        if link.partnership_id.is_empty() {
            continue;
        }
        let replace = links.get(&link.partnership_id).is_none_or(|existing| {
            link.lamport > existing.lamport
                || (link.lamport == existing.lamport
                    && link.origin_device_id > existing.origin_device_id)
        });
        if replace {
            let mut merged = link.clone();
            if let Some(existing) = links.get(&link.partnership_id) {
                if merged.partner_avatar.is_empty() && !existing.partner_avatar.is_empty() {
                    merged.partner_avatar.clone_from(&existing.partner_avatar);
                    merged
                        .partner_avatar_sha256
                        .clone_from(&existing.partner_avatar_sha256);
                }
                for (dev_id, name) in &existing.partner_device_names {
                    merged
                        .partner_device_names
                        .entry(dev_id.clone())
                        .or_insert_with(|| name.clone());
                }
                if existing.partner_sharing.is_some()
                    && (merged.partner_sharing.is_none()
                        || existing.partner_sharing_updated_at_unix_ms
                            > merged.partner_sharing_updated_at_unix_ms)
                {
                    merged.partner_sharing.clone_from(&existing.partner_sharing);
                    merged.partner_sharing_updated_at_unix_ms =
                        existing.partner_sharing_updated_at_unix_ms;
                }
            }
            links.insert(link.partnership_id.clone(), merged);
        } else if let Some(existing) = links.get_mut(&link.partnership_id) {
            if existing.partner_avatar.is_empty() && !link.partner_avatar.is_empty() {
                existing.partner_avatar.clone_from(&link.partner_avatar);
                existing
                    .partner_avatar_sha256
                    .clone_from(&link.partner_avatar_sha256);
            }
            for (dev_id, name) in &link.partner_device_names {
                existing
                    .partner_device_names
                    .entry(dev_id.clone())
                    .or_insert_with(|| name.clone());
            }
            if link.partner_sharing.is_some()
                && (existing.partner_sharing.is_none()
                    || link.partner_sharing_updated_at_unix_ms
                        > existing.partner_sharing_updated_at_unix_ms)
            {
                existing.partner_sharing.clone_from(&link.partner_sharing);
                existing.partner_sharing_updated_at_unix_ms =
                    link.partner_sharing_updated_at_unix_ms;
            }
        }
    }
    let mut tombs: BTreeMap<String, BuddyLinkTombstone> = BTreeMap::new();
    for tomb in local.tombstones.iter().chain(remote.tombstones.iter()) {
        if tomb.partnership_id.is_empty() {
            continue;
        }
        let replace = tombs
            .get(&tomb.partnership_id)
            .is_none_or(|existing| tomb.lamport >= existing.lamport);
        if replace {
            tombs.insert(tomb.partnership_id.clone(), tomb.clone());
        }
    }
    for (id, tomb) in &tombs {
        if links
            .get(id)
            .is_some_and(|link| tomb.lamport >= link.lamport)
        {
            links.remove(id);
        }
    }
    SyncedBuddyVault {
        links: links.into_values().collect(),
        tombstones: tombs.into_values().collect(),
    }
}

/// Merges two `SyncedAccountProfile` records via LWW on `updated_at_unix_ms` plus per-device name map merge.
#[must_use]
pub fn merge_account_profile(
    local: &SyncedAccountProfile,
    remote: &SyncedAccountProfile,
) -> SyncedAccountProfile {
    let primary = if remote.updated_at_unix_ms > local.updated_at_unix_ms {
        remote
    } else {
        local
    };
    let (device_names, device_name_updated_at_unix_ms) =
        crate::device_names::merge_device_names(local, remote);
    let avatar_bytes = if primary.avatar_bytes.len() <= SYNCED_AVATAR_MAX {
        primary.avatar_bytes.clone()
    } else {
        Vec::new()
    };
    let avatar_sha256 = if avatar_bytes.is_empty() {
        String::new()
    } else {
        primary.avatar_sha256.clone()
    };
    SyncedAccountProfile {
        display_name: primary.display_name.clone(),
        avatar_bytes,
        avatar_sha256,
        device_names,
        device_name_updated_at_unix_ms,
        updated_at_unix_ms: local.updated_at_unix_ms.max(remote.updated_at_unix_ms),
        recovery_backed_up_at_unix_ms: local
            .recovery_backed_up_at_unix_ms
            .max(remote.recovery_backed_up_at_unix_ms),
    }
}

/// Writes the binary `LBS1` `buddy-signers` file consumed by `lockin-ffi::protection_buddy`
/// from all active links in `vault`, so a freshly paired Linux desktop can verify signed
/// buddy unlock proofs immediately without re-pairing the accountability partner.
///
/// Format (matching `lockin-ffi::protection_buddy::read_signers`):
/// `"LBS1"` + `u16_le(count)` + per entry: `32B ed25519 pubkey` + `u16_le(id_len)` + `id_bytes`.
///
/// # Errors
/// Returns an IO error if the file cannot be written atomically.
pub fn write_buddy_signers_lbs1(dir: &Path, vault: &SyncedBuddyVault) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let active: Vec<&SyncedBuddyLink> = vault
        .links
        .iter()
        .filter(|l| {
            l.status() != PartnershipStatus::Unlinked
                && !l.partnership_id.is_empty()
                && l.partnership_id.len() <= 256
                && l.partner_ed25519_public_key.len() == 32
        })
        .take(32)
        .collect();
    let mut out = Vec::with_capacity(6 + active.len() * 64);
    out.extend_from_slice(b"LBS1");
    let count = u16::try_from(active.len()).unwrap_or(32);
    out.extend_from_slice(&count.to_le_bytes());
    for link in active {
        let id = link.partnership_id.as_bytes();
        let Ok(len) = u16::try_from(id.len()) else {
            continue;
        };
        out.extend_from_slice(&link.partner_ed25519_public_key);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(id);
    }
    let tmp = dir.join("buddy-signers.tmp");
    let dest = dir.join("buddy-signers");
    fs::write(&tmp, &out)?;
    fs::rename(&tmp, &dest)?;
    Ok(())
}

/// Merges two `SyncedRuntimeState`s (cross-device pass budgets, active grants, lockouts, strikes,
/// and Lychnikon prayer snapshot).
#[must_use]
pub fn merge_runtime_state(
    local: &SyncedRuntimeState,
    remote: &SyncedRuntimeState,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> SyncedRuntimeState {
    // 1. Night pass usage: per-(epoch_day, device_id) monotonic G-Counter max.
    let mut night_pass_usage = local.night_pass_usage.clone();
    for (key, r) in &remote.night_pass_usage {
        night_pass_usage
            .entry(key.clone())
            .and_modify(|l| {
                l.passes_used = l.passes_used.max(r.passes_used);
                l.budget_used_minutes = l.budget_used_minutes.max(r.budget_used_minutes);
                l.pass_ends_at_unix_ms = l.pass_ends_at_unix_ms.max(r.pass_ends_at_unix_ms);
            })
            .or_insert_with(|| r.clone());
    }

    // 2. Revoked grant IDs union.
    let revoked: BTreeSet<String> = local
        .revoked_grant_ids
        .iter()
        .chain(remote.revoked_grant_ids.iter())
        .cloned()
        .collect();

    // 3. Active grants union (excluding revoked and already-expired).
    let mut grants: BTreeMap<String, Grant> = BTreeMap::new();
    for grant in local
        .active_grants
        .iter()
        .chain(remote.active_grants.iter())
    {
        if grant.id.is_empty() || revoked.contains(&grant.id) {
            continue;
        }
        if now_unix_ms > 0 && grant.ends_at_unix_ms > 0 && grant.ends_at_unix_ms <= now_unix_ms {
            continue;
        }
        grants
            .entry(grant.id.clone())
            .and_modify(|existing| {
                if grant.ends_at_unix_ms > existing.ends_at_unix_ms {
                    *existing = grant.clone();
                }
            })
            .or_insert_with(|| grant.clone());
    }

    // 4. Lockouts union taking max deadline per flow_id.
    let mut lockouts: BTreeMap<String, Lockout> = BTreeMap::new();
    for lo in local.lockouts.iter().chain(remote.lockouts.iter()) {
        if lo.flow_id.is_empty() || (now_unix_ms > 0 && lo.until_unix_ms <= now_unix_ms) {
            continue;
        }
        lockouts
            .entry(lo.flow_id.clone())
            .and_modify(|existing| {
                existing.until_unix_ms = existing.until_unix_ms.max(lo.until_unix_ms);
            })
            .or_insert_with(|| lo.clone());
    }

    // 5. Package strikes union taking max counters & suspension per app_id.
    let mut strikes: BTreeMap<String, PackageStrike> = BTreeMap::new();
    for st in local.strikes.iter().chain(remote.strikes.iter()) {
        if st.app_id.is_empty() {
            continue;
        }
        strikes
            .entry(st.app_id.clone())
            .and_modify(|existing| {
                existing.screen_blocks = existing.screen_blocks.max(st.screen_blocks);
                existing.keyword_blocks = existing.keyword_blocks.max(st.keyword_blocks);
                existing.rule_blocks = existing.rule_blocks.max(st.rule_blocks);
                existing.suspended_until_unix_ms = existing
                    .suspended_until_unix_ms
                    .max(st.suspended_until_unix_ms);
                existing.os_suspend = existing.os_suspend || st.os_suspend;
            })
            .or_insert_with(|| st.clone());
    }

    // 6. Lychnikon prayer snapshot: newest updated_at wins.
    let prayer = match (&local.prayer, &remote.prayer) {
        (Some(l), Some(r)) => Some(if r.updated_at_unix_ms >= l.updated_at_unix_ms {
            r.clone()
        } else {
            l.clone()
        }),
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (None, None) => None,
    };

    let signals = merge_signals(
        &local.signals,
        &remote.signals,
        now_unix_ms,
        utc_offset_minutes,
    );

    SyncedRuntimeState {
        night_pass_usage,
        dead_until_unix_ms: local.dead_until_unix_ms.max(remote.dead_until_unix_ms),
        active_grants: grants.into_values().collect(),
        revoked_grant_ids: revoked.into_iter().collect(),
        lockouts: lockouts.into_values().collect(),
        strikes: strikes.into_values().collect(),
        prayer,
        signals,
    }
}

fn merge_signals(
    local: &[SignalValue],
    remote: &[SignalValue],
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Vec<SignalValue> {
    let mut signals_map: BTreeMap<(String, String, String), SignalValue> = BTreeMap::new();
    for sig in local.iter().chain(remote.iter()) {
        let Some(sig) = live_signal(sig, now_unix_ms, utc_offset_minutes) else {
            continue;
        };
        let k = (
            sig.extension_id.clone(),
            sig.signal_id.clone(),
            sig.key.clone(),
        );
        signals_map
            .entry(k)
            .and_modify(|existing| {
                if sig.observed_at_unix_ms >= existing.observed_at_unix_ms {
                    *existing = sig.clone();
                }
            })
            .or_insert(sig);
    }
    signals_map.into_values().collect()
}

/// Stamps a Lychnikon fact that was stored with no expiry, then drops it once
/// that 6:00 AM has passed. Other extensions keep a zero expiry.
fn live_signal(
    sig: &SignalValue,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Option<SignalValue> {
    if sig.extension_id.is_empty() || sig.signal_id.is_empty() {
        return None;
    }
    let mut sig = sig.clone();
    if sig.extension_id == LYCHNIKON_EXTENSION_ID {
        sig.expires_at_unix_ms = lychnikon_deadline(
            sig.observed_at_unix_ms,
            sig.expires_at_unix_ms,
            utc_offset_minutes,
        );
    }
    if still_current(sig.expires_at_unix_ms, now_unix_ms) {
        Some(sig)
    } else {
        None
    }
}

/// Returns active synced extension signals suitable for `EvalContext.signals`.
///
/// Lychnikon facts with no stored expiry lapse at the next 6:00 AM local time.
/// The prayer snapshot fills `morning_done` / `evening_done` only while that
/// same deadline is still ahead.
#[must_use]
pub fn effective_signals(
    state: &SyncedRuntimeState,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Vec<SignalValue> {
    let mut out: Vec<SignalValue> = state
        .signals
        .iter()
        .filter_map(|sig| live_signal(sig, now_unix_ms, utc_offset_minutes))
        .collect();
    let has_lychnikon = out.iter().any(|s| s.extension_id == LYCHNIKON_EXTENSION_ID);
    if !has_lychnikon && let Some(prayer) = &state.prayer {
        let deadline = lychnikon_deadline(prayer.updated_at_unix_ms, 0, utc_offset_minutes);
        if still_current(deadline, now_unix_ms) {
            for (id, done) in [
                ("morning_done", prayer.morning_done),
                ("evening_done", prayer.evening_done),
            ] {
                out.push(SignalValue {
                    extension_id: LYCHNIKON_EXTENSION_ID.to_owned(),
                    signal_id: id.to_owned(),
                    key: String::new(),
                    value: Some(Value {
                        kind: Some(value::Kind::BoolValue(done)),
                    }),
                    observed_at_unix_ms: prayer.updated_at_unix_ms,
                    expires_at_unix_ms: deadline,
                });
            }
        }
    }
    out
}

/// Formats a concise human-readable summary of live synced facts (e.g. prayer status + count).
#[must_use]
pub fn summarize_synced_facts(
    state: &SyncedRuntimeState,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> String {
    let signals = effective_signals(state, now_unix_ms, utc_offset_minutes);
    if signals.is_empty() {
        return String::new();
    }
    let bool_fact = |ext: &str, id: &str| -> Option<bool> {
        signals.iter().find_map(|s| {
            if s.extension_id == ext && s.signal_id == id {
                match s.value.as_ref().and_then(|v| v.kind.as_ref()) {
                    Some(value::Kind::BoolValue(b)) => Some(*b),
                    _ => None,
                }
            } else {
                None
            }
        })
    };
    let mut parts = Vec::new();
    if bool_fact(LYCHNIKON_EXTENSION_ID, "morning_enabled").unwrap_or(false)
        && let Some(done) = bool_fact(LYCHNIKON_EXTENSION_ID, "morning_done")
    {
        parts.push(if done {
            "Morning prayers done"
        } else {
            "Morning prayers open"
        });
    }
    if bool_fact(LYCHNIKON_EXTENSION_ID, "readings_enabled").unwrap_or(false)
        && let Some(done) = bool_fact(LYCHNIKON_EXTENSION_ID, "readings_done")
    {
        parts.push(if done {
            "Readings done"
        } else {
            "Readings open"
        });
    }
    if bool_fact(LYCHNIKON_EXTENSION_ID, "evening_enabled").unwrap_or(false)
        && let Some(done) = bool_fact(LYCHNIKON_EXTENSION_ID, "evening_done")
    {
        parts.push(if done {
            "Evening prayers done"
        } else {
            "Evening prayers open"
        });
    }
    if parts.is_empty() {
        format!("{} live facts synced", signals.len())
    } else {
        format!("{} · {} facts", parts.join(" · "), signals.len())
    }
}

/// Computes total cross-device night pass usage (`passes_used`, `budget_used_minutes`) for `night_epoch_day`.
#[must_use]
pub fn combined_night_pass_totals(state: &SyncedRuntimeState, night_epoch_day: i64) -> (i32, i32) {
    state
        .night_pass_usage
        .values()
        .filter(|u| u.night_of_epoch_day == night_epoch_day)
        .fold((0i32, 0i32), |(p, m), u| {
            (
                p.saturating_add(u.passes_used),
                m.saturating_add(u.budget_used_minutes),
            )
        })
}

/// Records this device's contribution to the cross-device night pass usage G-Counter.
pub fn record_local_night_usage(
    state: &mut SyncedRuntimeState,
    night_epoch_day: i64,
    device_id: &str,
    passes_used: i32,
    budget_used_minutes: i32,
    pass_ends_at_unix_ms: i64,
) {
    let key = format!("{night_epoch_day}:{device_id}");
    state.night_pass_usage.insert(
        key,
        DeviceNightPassUsage {
            night_of_epoch_day: night_epoch_day,
            device_id: device_id.to_owned(),
            passes_used,
            budget_used_minutes,
            pass_ends_at_unix_ms,
        },
    );
}

/// Merges two `SyncedDeviceApps` inventories per `device_id` using LWW on `updated_at_unix_ms`.
#[must_use]
pub fn merge_device_apps(local: &SyncedDeviceApps, remote: &SyncedDeviceApps) -> SyncedDeviceApps {
    let mut by_device = local.by_device.clone();
    for (dev_id, remote_inv) in &remote.by_device {
        if dev_id.is_empty() {
            continue;
        }
        by_device
            .entry(dev_id.clone())
            .and_modify(|existing: &mut DeviceAppInventory| {
                if remote_inv.updated_at_unix_ms >= existing.updated_at_unix_ms {
                    *existing = remote_inv.clone();
                }
            })
            .or_insert_with(|| remote_inv.clone());
    }
    SyncedDeviceApps { by_device }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::sync::v1::{SyncedAppEntry, SyncedPrayerSnapshot};

    fn bool_sig(ext: &str, id: &str, v: bool, observed: i64, expires: i64) -> SignalValue {
        SignalValue {
            extension_id: ext.to_owned(),
            signal_id: id.to_owned(),
            key: String::new(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(v)),
            }),
            observed_at_unix_ms: observed,
            expires_at_unix_ms: expires,
        }
    }

    #[test]
    fn merges_live_prayer_signals_lww_and_prunes_expired() {
        let local = SyncedRuntimeState {
            signals: vec![
                bool_sig(LYCHNIKON_EXTENSION_ID, "morning_enabled", true, 1000, 0),
                bool_sig(LYCHNIKON_EXTENSION_ID, "morning_done", false, 1000, 0),
                bool_sig("lock-in.extension.calendar", "in_meeting", true, 500, 1500),
            ],
            ..SyncedRuntimeState::default()
        };
        let remote = SyncedRuntimeState {
            signals: vec![
                bool_sig(LYCHNIKON_EXTENSION_ID, "morning_done", true, 2000, 0),
                bool_sig(LYCHNIKON_EXTENSION_ID, "readings_enabled", true, 2000, 0),
                bool_sig(LYCHNIKON_EXTENSION_ID, "readings_done", false, 2000, 0),
            ],
            ..SyncedRuntimeState::default()
        };
        let merged = merge_runtime_state(&local, &remote, 2500, 0);
        let eff = effective_signals(&merged, 2500, 0);
        // Expired calendar signal (expires=1500 <= 2500) is dropped; 4 Lychnikon signals survive.
        assert_eq!(eff.len(), 4);
        let morning = eff
            .iter()
            .find(|s| s.signal_id == "morning_done")
            .and_then(|s| s.value.as_ref())
            .and_then(|v| v.kind.as_ref());
        assert_eq!(morning, Some(&value::Kind::BoolValue(true)));
        let summary = summarize_synced_facts(&merged, 2500, 0);
        assert!(summary.contains("Morning prayers done"), "got: {summary}");
        assert!(summary.contains("Readings open"), "got: {summary}");
    }

    #[test]
    fn lychnikon_facts_without_an_expiry_lapse_at_the_next_six_am() {
        const EST: i32 = -5 * 60;
        const AT_236: i64 = 1_796_715_392_000;
        const AT_258: i64 = 1_796_716_681_000;
        const AT_800: i64 = 1_796_734_800_000;
        const AT_1000: i64 = 1_796_742_000_000;
        const AFTERNOON: i64 = 1_796_755_560_000;
        const NEXT_SUNRISE: i64 = 1_796_814_000_000;

        let stale = SyncedRuntimeState {
            signals: vec![bool_sig(
                LYCHNIKON_EXTENSION_ID,
                "morning_done",
                true,
                AT_236,
                0,
            )],
            prayer: Some(SyncedPrayerSnapshot {
                morning_done: true,
                evening_done: false,
                usage_day_epoch: 20_795,
                updated_at_unix_ms: AT_258,
                source_device_id: "phone".to_owned(),
            }),
            ..SyncedRuntimeState::default()
        };
        let afternoon = effective_signals(&stale, AFTERNOON, EST);
        assert!(
            afternoon
                .iter()
                .all(|sig| sig.extension_id != LYCHNIKON_EXTENSION_ID),
            "yesterday's done flag must not survive 6:00 AM"
        );

        let fresh = SyncedRuntimeState {
            signals: vec![bool_sig(
                LYCHNIKON_EXTENSION_ID,
                "morning_done",
                true,
                AT_800,
                0,
            )],
            ..SyncedRuntimeState::default()
        };
        let morning = effective_signals(&fresh, AT_1000, EST);
        let done = morning
            .iter()
            .find(|sig| sig.signal_id == "morning_done")
            .expect("same-day completion");
        assert_eq!(done.expires_at_unix_ms, NEXT_SUNRISE);

        let only_snapshot = SyncedRuntimeState {
            prayer: Some(SyncedPrayerSnapshot {
                morning_done: true,
                evening_done: false,
                updated_at_unix_ms: AT_800,
                ..SyncedPrayerSnapshot::default()
            }),
            ..SyncedRuntimeState::default()
        };
        let held = effective_signals(&only_snapshot, AT_1000, EST);
        assert_eq!(held.len(), 2);
        assert!(
            held.iter()
                .all(|sig| sig.expires_at_unix_ms == NEXT_SUNRISE)
        );
        assert!(
            effective_signals(&only_snapshot, NEXT_SUNRISE, EST)
                .iter()
                .all(|sig| sig.extension_id != LYCHNIKON_EXTENSION_ID)
        );
    }

    #[test]
    fn merges_device_apps_per_device_lww() {
        let mut local = SyncedDeviceApps::default();
        local.by_device.insert(
            "dev-linux".to_owned(),
            DeviceAppInventory {
                device_id: "dev-linux".to_owned(),
                display_name: "cappx13".to_owned(),
                platform: 2,
                updated_at_unix_ms: 2000,
                apps: vec![SyncedAppEntry {
                    app_id: "vesktop".to_owned(),
                    label: "Vesktop".to_owned(),
                    icon: vec![7, 7],
                }],
            },
        );
        local.by_device.insert(
            "dev-pixel".to_owned(),
            DeviceAppInventory {
                device_id: "dev-pixel".to_owned(),
                display_name: "Pixel".to_owned(),
                platform: 1,
                updated_at_unix_ms: 1000,
                apps: vec![SyncedAppEntry {
                    app_id: "com.discord".to_owned(),
                    label: "Discord".to_owned(),
                    icon: vec![1, 2, 3],
                }],
            },
        );
        let mut remote = SyncedDeviceApps::default();
        remote.by_device.insert(
            "dev-pixel".to_owned(),
            DeviceAppInventory {
                device_id: "dev-pixel".to_owned(),
                display_name: "Pixel 11 Pro".to_owned(),
                platform: 1,
                updated_at_unix_ms: 3000,
                apps: vec![
                    SyncedAppEntry {
                        app_id: "com.discord".to_owned(),
                        label: "Discord".to_owned(),
                        icon: vec![4, 5, 6],
                    },
                    SyncedAppEntry {
                        app_id: "com.msob7y.namida".to_owned(),
                        label: "Namida".to_owned(),
                        icon: vec![],
                    },
                ],
            },
        );
        let merged = merge_device_apps(&local, &remote);
        assert_eq!(merged.by_device.len(), 2);
        assert_eq!(merged.by_device["dev-linux"].display_name, "cappx13");
        assert_eq!(merged.by_device["dev-pixel"].display_name, "Pixel 11 Pro");
        assert_eq!(merged.by_device["dev-pixel"].apps.len(), 2);
        assert_eq!(merged.by_device["dev-linux"].apps[0].icon, vec![7, 7]);
        assert_eq!(merged.by_device["dev-pixel"].apps[0].icon, vec![4, 5, 6]);
    }

    #[test]
    fn fit_synced_icons_drops_oversize_and_keeps_the_budget() {
        let mut apps = vec![SyncedAppEntry {
            app_id: "big".to_owned(),
            label: "Big".to_owned(),
            icon: vec![9; SYNCED_ICON_MAX + 1],
        }];
        for index in 0..150 {
            apps.push(SyncedAppEntry {
                app_id: format!("app-{index}"),
                label: format!("App {index}"),
                icon: vec![1; SYNCED_ICON_MAX],
            });
        }
        fit_synced_icons(&mut apps);
        assert!(apps[0].icon.is_empty(), "over 12 KiB is dropped");
        let total: usize = apps.iter().map(|app| app.icon.len()).sum();
        assert!(total <= SYNCED_ICON_BUDGET);
        assert!(total > SYNCED_ICON_BUDGET - SYNCED_ICON_MAX);
        assert!(apps.iter().skip(1).any(|app| !app.icon.is_empty()));
    }

    #[test]
    fn merges_account_profile_lww_and_unions_device_names() {
        let mut local = SyncedAccountProfile {
            display_name: "Old Name".to_owned(),
            avatar_bytes: vec![1, 2, 3],
            avatar_sha256: "old".to_owned(),
            updated_at_unix_ms: 1000,
            recovery_backed_up_at_unix_ms: 5000,
            ..SyncedAccountProfile::default()
        };
        local
            .device_names
            .insert("dev-phone".to_owned(), "Pixel 11 Pro".to_owned());

        let mut remote = SyncedAccountProfile {
            display_name: "Chris".to_owned(),
            avatar_bytes: vec![4, 5, 6],
            avatar_sha256: "new".to_owned(),
            updated_at_unix_ms: 2000,
            recovery_backed_up_at_unix_ms: 0,
            ..SyncedAccountProfile::default()
        };
        remote
            .device_names
            .insert("dev-pc".to_owned(), "Arch Desktop".to_owned());

        let merged = merge_account_profile(&local, &remote);
        assert_eq!(merged.display_name, "Chris");
        assert_eq!(merged.avatar_bytes, vec![4, 5, 6]);
        assert_eq!(merged.avatar_sha256, "new");
        assert_eq!(merged.recovery_backed_up_at_unix_ms, 5000);
        assert_eq!(merged.device_names["dev-phone"], "Pixel 11 Pro");
        assert_eq!(merged.device_names["dev-pc"], "Arch Desktop");
    }
}
