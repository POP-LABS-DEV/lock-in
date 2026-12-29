//! Per-device display names inside the encrypted account profile.
//!
//! A stamped rename wins for that device id. Names written before stamps
//! existed take the profile's `updated_at_unix_ms` and lose to any stamped name.

use std::collections::{HashMap, HashSet};

use lockin_proto::sync::v1::SyncedAccountProfile;

#[derive(Clone, Copy)]
enum NameStamp {
    /// Written by a client that records a per-device time.
    Exact(i64),
    /// Older profile. Every name on it shares `updated_at_unix_ms`.
    Legacy(i64),
}

struct NameEntry<'a> {
    name: &'a str,
    stamp: NameStamp,
}

/// Merges device names. The higher stamp wins per device id.
#[must_use]
pub fn merge_device_names(
    local: &SyncedAccountProfile,
    remote: &SyncedAccountProfile,
) -> (HashMap<String, String>, HashMap<String, i64>) {
    let mut ids = HashSet::new();
    ids.extend(local.device_names.keys().cloned());
    ids.extend(remote.device_names.keys().cloned());
    let mut names = HashMap::new();
    let mut stamps = HashMap::new();
    for id in ids {
        if id.is_empty() {
            continue;
        }
        let chosen = choose_name(local, remote, &id);
        let Some(chosen) = chosen else {
            continue;
        };
        let name = chosen.name.trim();
        if name.is_empty() {
            continue;
        }
        names.insert(id.clone(), name.to_owned());
        let stored = match chosen.stamp {
            NameStamp::Exact(millis) | NameStamp::Legacy(millis) => millis.max(0),
        };
        if stored > 0 {
            stamps.insert(id, stored);
        }
    }
    (names, stamps)
}

/// True when this device id has a per-device rename time.
#[must_use]
pub fn has_exact_device_name_stamp(profile: &SyncedAccountProfile, device_id: &str) -> bool {
    profile
        .device_name_updated_at_unix_ms
        .get(device_id)
        .is_some_and(|stamp| *stamp > 0)
}

/// Local name that should be written into the profile, if any.
///
/// An explicit custom name replaces an unstamped entry. A fallback name
/// (hostname or model) only fills a device that has no name yet. A stamped
/// name from another device is left alone.
#[must_use]
pub fn publish_local_device_name(
    profile: &SyncedAccountProfile,
    device_id: &str,
    explicit: &str,
    fallback: &str,
) -> Option<String> {
    let current = profile
        .device_names
        .get(device_id)
        .map_or("", |name| name.trim());
    let explicit = explicit.trim();
    let fallback = fallback.trim();
    if !explicit.is_empty()
        && explicit != current
        && !has_exact_device_name_stamp(profile, device_id)
    {
        return Some(explicit.to_owned());
    }
    if current.is_empty() && explicit.is_empty() && !fallback.is_empty() {
        return Some(fallback.to_owned());
    }
    None
}

/// Writes one device name and its stamp onto `profile`.
pub fn write_device_name(
    profile: &mut SyncedAccountProfile,
    device_id: &str,
    name: &str,
    now_unix_ms: i64,
) {
    let trimmed = name.trim();
    if device_id.is_empty() || trimmed.is_empty() {
        return;
    }
    profile
        .device_names
        .insert(device_id.to_owned(), trimmed.to_owned());
    profile
        .device_name_updated_at_unix_ms
        .insert(device_id.to_owned(), now_unix_ms);
    if profile.updated_at_unix_ms < now_unix_ms {
        profile.updated_at_unix_ms = now_unix_ms;
    }
}

/// Encrypted name when one is set. Otherwise the relay label, unless that
/// label is the raw device id.
#[must_use]
pub fn synced_device_label(
    profile: &SyncedAccountProfile,
    device_id: &str,
    relay_name: &str,
) -> String {
    if let Some(name) = profile.device_names.get(device_id) {
        let trimmed = name.trim();
        if !trimmed.is_empty() && trimmed != device_id {
            return trimmed.to_owned();
        }
    }
    let relay = relay_name.trim();
    if !relay.is_empty() && relay != device_id {
        return relay.to_owned();
    }
    String::new()
}

fn choose_name<'a>(
    local: &'a SyncedAccountProfile,
    remote: &'a SyncedAccountProfile,
    device_id: &str,
) -> Option<NameEntry<'a>> {
    match (name_entry(local, device_id), name_entry(remote, device_id)) {
        (Some(left), Some(right)) if stamp_beats(left.stamp, right.stamp) => Some(left),
        (Some(left), Some(right)) if stamp_beats(right.stamp, left.stamp) => Some(right),
        (Some(left), Some(right)) => {
            if remote.updated_at_unix_ms > local.updated_at_unix_ms {
                Some(right)
            } else {
                Some(left)
            }
        }
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    }
}

fn name_entry<'a>(profile: &'a SyncedAccountProfile, device_id: &str) -> Option<NameEntry<'a>> {
    let name = profile.device_names.get(device_id)?;
    if name.trim().is_empty() {
        return None;
    }
    Some(NameEntry {
        name,
        stamp: name_stamp(profile, device_id),
    })
}

fn name_stamp(profile: &SyncedAccountProfile, device_id: &str) -> NameStamp {
    if let Some(&stamp) = profile.device_name_updated_at_unix_ms.get(device_id)
        && stamp > 0
    {
        return NameStamp::Exact(stamp);
    }
    let stamped = profile
        .device_name_updated_at_unix_ms
        .values()
        .any(|stamp| *stamp > 0);
    if stamped {
        NameStamp::Exact(0)
    } else {
        NameStamp::Legacy(profile.updated_at_unix_ms.max(0))
    }
}

fn stamp_beats(left: NameStamp, right: NameStamp) -> bool {
    match (left, right) {
        (NameStamp::Exact(left_ms), NameStamp::Legacy(_)) => left_ms > 0,
        (NameStamp::Legacy(_), NameStamp::Exact(right_ms)) => right_ms <= 0,
        (
            NameStamp::Exact(left_ms) | NameStamp::Legacy(left_ms),
            NameStamp::Exact(right_ms) | NameStamp::Legacy(right_ms),
        ) => left_ms > right_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::{publish_local_device_name, synced_device_label, write_device_name};
    use crate::state_merge::merge_account_profile;
    use lockin_proto::sync::v1::SyncedAccountProfile;

    #[test]
    fn legacy_profiles_still_union_and_prefer_the_newer_profile() {
        let mut local = SyncedAccountProfile {
            updated_at_unix_ms: 1000,
            ..SyncedAccountProfile::default()
        };
        local
            .device_names
            .insert("dev-phone".to_owned(), "Old Pixel".to_owned());
        let mut remote = SyncedAccountProfile {
            display_name: "Chris".to_owned(),
            updated_at_unix_ms: 2000,
            ..SyncedAccountProfile::default()
        };
        remote
            .device_names
            .insert("dev-phone".to_owned(), "Pixel 11 Pro".to_owned());
        remote
            .device_names
            .insert("dev-pc".to_owned(), "Arch Desktop".to_owned());

        let merged = merge_account_profile(&local, &remote);
        assert_eq!(merged.display_name, "Chris");
        assert_eq!(merged.device_names["dev-phone"], "Pixel 11 Pro");
        assert_eq!(merged.device_names["dev-pc"], "Arch Desktop");
        assert_eq!(merged.device_name_updated_at_unix_ms["dev-phone"], 2000);
        assert_eq!(merged.device_name_updated_at_unix_ms["dev-pc"], 2000);
    }

    #[test]
    fn stamped_rename_beats_a_newer_unstamped_profile() {
        let mut local = SyncedAccountProfile {
            updated_at_unix_ms: 100,
            ..SyncedAccountProfile::default()
        };
        write_device_name(&mut local, "dev-pc", "Desk", 100);
        let mut remote = SyncedAccountProfile {
            display_name: "Chris".to_owned(),
            updated_at_unix_ms: 9000,
            ..SyncedAccountProfile::default()
        };
        remote
            .device_names
            .insert("dev-pc".to_owned(), "cap".to_owned());

        let merged = merge_account_profile(&local, &remote);
        assert_eq!(merged.display_name, "Chris");
        assert_eq!(merged.device_names["dev-pc"], "Desk");
        assert_eq!(merged.device_name_updated_at_unix_ms["dev-pc"], 100);
    }

    #[test]
    fn newer_stamp_wins_between_two_renames() {
        let mut local = SyncedAccountProfile::default();
        write_device_name(&mut local, "dev-phone", "Pixel", 1000);
        let mut remote = SyncedAccountProfile::default();
        write_device_name(&mut remote, "dev-phone", "Pocket", 2000);

        let merged = merge_account_profile(&local, &remote);
        assert_eq!(merged.device_names["dev-phone"], "Pocket");
        assert_eq!(merged.device_name_updated_at_unix_ms["dev-phone"], 2000);
    }

    #[test]
    fn publish_rules_keep_a_stamped_name() {
        let mut profile = SyncedAccountProfile::default();
        write_device_name(&mut profile, "dev-pc", "Desk", 50);
        assert_eq!(
            publish_local_device_name(&profile, "dev-pc", "cap", "cap"),
            None
        );
        assert_eq!(
            publish_local_device_name(&SyncedAccountProfile::default(), "dev-pc", "", "cap"),
            Some("cap".to_owned())
        );
        let mut legacy = SyncedAccountProfile {
            updated_at_unix_ms: 10,
            ..SyncedAccountProfile::default()
        };
        legacy
            .device_names
            .insert("dev-pc".to_owned(), "cap".to_owned());
        assert_eq!(
            publish_local_device_name(&legacy, "dev-pc", "Desk", "Desk"),
            Some("Desk".to_owned())
        );
    }

    #[test]
    fn label_prefers_the_encrypted_name() {
        let mut profile = SyncedAccountProfile::default();
        profile
            .device_names
            .insert("abc".to_owned(), "Desk".to_owned());
        assert_eq!(synced_device_label(&profile, "abc", "abc"), "Desk");
        assert_eq!(
            synced_device_label(&SyncedAccountProfile::default(), "abc", "abc"),
            ""
        );
        assert_eq!(
            synced_device_label(&SyncedAccountProfile::default(), "abc", "cap"),
            "cap"
        );
    }
}
