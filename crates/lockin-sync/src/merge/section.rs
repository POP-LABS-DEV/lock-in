use std::collections::{BTreeSet, HashMap};

use lockin_proto::builtin::v1::ContextConfig;
use lockin_proto::commitment::v1::PendingActivation;
use lockin_proto::sync::v1::{ItemClock, ItemKind, PolicyBundle, Tombstone};
use lockin_runtime::lamport::{ENTRY_BLUETOOTH, ENTRY_NETWORK, ENTRY_PLACE, SECTION_CONTEXT};
use prost::Message;

use super::clock::{ClockKey, Stamp, merge_collection, stamp_set, strictly_newer, tomb_replaces};

fn context_scalar(context: &ContextConfig) -> ContextConfig {
    ContextConfig {
        speed_sustain_seconds: context.speed_sustain_seconds,
        ..ContextConfig::default()
    }
}

fn entry_id(prefix: &str, id: &str) -> String {
    if id.is_empty() {
        String::new()
    } else {
        format!("{prefix}:{id}")
    }
}

#[derive(Clone, Copy)]
enum SectionSide {
    Absent,
    Local,
    Remote,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_section<T: Clone + Message>(
    id: &str,
    local: Option<&T>,
    remote: Option<&T>,
    local_clocks: &HashMap<ClockKey, Stamp>,
    remote_clocks: &HashMap<ClockKey, Stamp>,
    local_tombs: &HashMap<ClockKey, (u64, i64)>,
    remote_tombs: &HashMap<ClockKey, (u64, i64)>,
    out_clocks: &mut Vec<ItemClock>,
    out_tombs: &mut Vec<Tombstone>,
) -> Option<T> {
    let local_bytes = local.map_or_default(Message::encode_to_vec);
    let remote_bytes = remote.map_or_default(Message::encode_to_vec);
    let key = (i32::from(ItemKind::Section), id.to_owned());
    let local_stamp = local_clocks.get(&key).cloned().unwrap_or_else(Stamp::empty);
    let remote_stamp = remote_clocks
        .get(&key)
        .cloned()
        .unwrap_or_else(Stamp::empty);
    let mut side = SectionSide::Absent;
    let mut stamp = Stamp::empty();
    if !local_bytes.is_empty() {
        side = SectionSide::Local;
        stamp = local_stamp.clone();
    }
    if !remote_bytes.is_empty() {
        let replace = match side {
            SectionSide::Absent => true,
            SectionSide::Local => {
                if strictly_newer(&remote_stamp, &stamp) {
                    true
                } else if !stamp_set(&stamp)
                    && !stamp_set(&remote_stamp)
                    && remote_bytes != local_bytes
                {
                    remote_bytes > local_bytes
                } else {
                    false
                }
            }
            SectionSide::Remote => false,
        };
        if replace {
            side = SectionSide::Remote;
            stamp = remote_stamp;
        }
    }
    let item_stamp = match side {
        SectionSide::Absent => None,
        _ => Some(stamp.clone()),
    };
    let mut deleted: Option<(u64, i64)> = None;
    for tombs in [local_tombs, remote_tombs] {
        if let Some(&(lamport, deleted_at)) = tombs.get(&key) {
            let tomb = Stamp {
                updated_at: deleted_at,
                lamport,
                origin: String::new(),
            };
            let current = deleted.map(|(lamport, deleted_at)| Stamp {
                updated_at: deleted_at,
                lamport,
                origin: String::new(),
            });
            let against = current.as_ref().or(item_stamp.as_ref());
            if tomb_replaces(&tomb, against) {
                deleted = Some((lamport, deleted_at));
            }
        }
    }
    if let Some((lamport, deleted_at)) = deleted {
        out_tombs.push(Tombstone {
            item_id: id.to_owned(),
            kind: i32::from(ItemKind::Section),
            lamport,
            deleted_at_unix_ms: deleted_at,
        });
        return None;
    }
    let value = match side {
        SectionSide::Absent => return None,
        SectionSide::Local => local.cloned(),
        SectionSide::Remote => remote.cloned(),
    };
    if stamp_set(&stamp) {
        out_clocks.push(ItemClock {
            item_id: id.to_owned(),
            kind: i32::from(ItemKind::Section),
            lamport: stamp.lamport,
            origin_device_id: stamp.origin,
            updated_at_unix_ms: stamp.updated_at,
        });
    }
    value
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_ids(
    prefix: &str,
    local: &[String],
    remote: &[String],
    local_clocks: &HashMap<ClockKey, Stamp>,
    remote_clocks: &HashMap<ClockKey, Stamp>,
    local_tombs: &HashMap<ClockKey, (u64, i64)>,
    remote_tombs: &HashMap<ClockKey, (u64, i64)>,
    out_clocks: &mut Vec<ItemClock>,
    out_tombs: &mut Vec<Tombstone>,
) -> Vec<String> {
    let kind = i32::from(ItemKind::Entry);
    let needle = format!("{prefix}:");
    let mut ids = BTreeSet::new();
    for id in local.iter().chain(remote) {
        if !id.is_empty() {
            ids.insert(id.clone());
        }
    }
    for tombs in [local_tombs, remote_tombs] {
        for &(tomb_kind, ref id) in tombs.keys() {
            if tomb_kind == kind
                && let Some(bare) = id.strip_prefix(&needle)
                && !bare.is_empty()
            {
                ids.insert(bare.to_owned());
            }
        }
    }
    let mut kept = Vec::new();
    for id in ids {
        let key_id = entry_id(prefix, &id);
        let key = (kind, key_id.clone());
        let mut present: Option<Stamp> = None;
        if local.iter().any(|item| item == &id) {
            present = Some(local_clocks.get(&key).cloned().unwrap_or_else(Stamp::empty));
        }
        if remote.iter().any(|item| item == &id) {
            let stamp = remote_clocks
                .get(&key)
                .cloned()
                .unwrap_or_else(Stamp::empty);
            let replace = match &present {
                None => true,
                Some(existing) => strictly_newer(&stamp, existing),
            };
            if replace {
                present = Some(stamp);
            }
        }
        let mut deleted: Option<(u64, i64)> = None;
        for tombs in [local_tombs, remote_tombs] {
            if let Some(&(lamport, deleted_at)) = tombs.get(&key) {
                let tomb = Stamp {
                    updated_at: deleted_at,
                    lamport,
                    origin: String::new(),
                };
                let current = deleted.map(|(lamport, deleted_at)| Stamp {
                    updated_at: deleted_at,
                    lamport,
                    origin: String::new(),
                });
                let against = current.as_ref().or(present.as_ref());
                if tomb_replaces(&tomb, against) {
                    deleted = Some((lamport, deleted_at));
                }
            }
        }
        if let Some((lamport, deleted_at)) = deleted {
            out_tombs.push(Tombstone {
                item_id: key_id,
                kind,
                lamport,
                deleted_at_unix_ms: deleted_at,
            });
            continue;
        }
        if let Some(stamp) = present {
            if stamp_set(&stamp) {
                out_clocks.push(ItemClock {
                    item_id: key_id,
                    kind,
                    lamport: stamp.lamport,
                    origin_device_id: stamp.origin,
                    updated_at_unix_ms: stamp.updated_at,
                });
            }
            kept.push(id);
        }
    }
    kept
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_context(
    local: &PolicyBundle,
    remote: &PolicyBundle,
    local_clocks: &HashMap<ClockKey, Stamp>,
    remote_clocks: &HashMap<ClockKey, Stamp>,
    local_tombs: &HashMap<ClockKey, (u64, i64)>,
    remote_tombs: &HashMap<ClockKey, (u64, i64)>,
    out_clocks: &mut Vec<ItemClock>,
    out_tombs: &mut Vec<Tombstone>,
) -> Option<ContextConfig> {
    if local.context.is_none() && remote.context.is_none() {
        return None;
    }
    let local_scalar = local.context.as_ref().map(context_scalar);
    let remote_scalar = remote.context.as_ref().map(context_scalar);
    let mut base = merge_section(
        SECTION_CONTEXT,
        local_scalar.as_ref(),
        remote_scalar.as_ref(),
        local_clocks,
        remote_clocks,
        local_tombs,
        remote_tombs,
        out_clocks,
        out_tombs,
    )
    .unwrap_or_default();
    let local_places = local
        .context
        .as_ref()
        .map_or(&[][..], |c| c.places.as_slice());
    let remote_places = remote
        .context
        .as_ref()
        .map_or(&[][..], |c| c.places.as_slice());
    base.places = merge_collection(
        ItemKind::Entry,
        local_places,
        remote_places,
        |place| entry_id(ENTRY_PLACE, &place.id),
        local_clocks,
        remote_clocks,
        local_tombs,
        remote_tombs,
        out_clocks,
        out_tombs,
    );
    let local_networks = local
        .context
        .as_ref()
        .map_or(&[][..], |c| c.networks.as_slice());
    let remote_networks = remote
        .context
        .as_ref()
        .map_or(&[][..], |c| c.networks.as_slice());
    base.networks = merge_collection(
        ItemKind::Entry,
        local_networks,
        remote_networks,
        |network| entry_id(ENTRY_NETWORK, &network.id),
        local_clocks,
        remote_clocks,
        local_tombs,
        remote_tombs,
        out_clocks,
        out_tombs,
    );
    let local_bluetooth = local
        .context
        .as_ref()
        .map_or(&[][..], |c| c.bluetooth.as_slice());
    let remote_bluetooth = remote
        .context
        .as_ref()
        .map_or(&[][..], |c| c.bluetooth.as_slice());
    base.bluetooth = merge_collection(
        ItemKind::Entry,
        local_bluetooth,
        remote_bluetooth,
        |device| entry_id(ENTRY_BLUETOOTH, &device.id),
        local_clocks,
        remote_clocks,
        local_tombs,
        remote_tombs,
        out_clocks,
        out_tombs,
    );
    Some(base)
}

pub(super) fn merge_activation(
    local: Option<&PendingActivation>,
    remote: Option<&PendingActivation>,
    remote_wins: bool,
) -> Option<PendingActivation> {
    match (local, remote) {
        (None, None) => None,
        (Some(local), None) => Some(local.clone()),
        (None, Some(remote)) => Some(remote.clone()),
        (Some(local), Some(remote)) => {
            let pick_remote = if local.updated_at_unix_ms == remote.updated_at_unix_ms {
                remote_wins
            } else {
                remote.updated_at_unix_ms > local.updated_at_unix_ms
            };
            Some(if pick_remote {
                remote.clone()
            } else {
                local.clone()
            })
        }
    }
}
