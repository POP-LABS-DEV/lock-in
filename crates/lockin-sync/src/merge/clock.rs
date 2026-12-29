use std::collections::{BTreeMap, HashMap};

use lockin_proto::sync::v1::{ItemClock, ItemKind, PolicyBundle, Tombstone};

#[derive(Clone)]
pub(super) struct Stamp {
    pub(super) updated_at: i64,
    pub(super) lamport: u64,
    pub(super) origin: String,
}

impl Stamp {
    pub(super) fn empty() -> Self {
        Self {
            updated_at: 0,
            lamport: 0,
            origin: String::new(),
        }
    }
}

#[derive(Clone)]
struct Slot<T> {
    item: Option<T>,
    lamport: u64,
    origin: String,
    updated_at: i64,
    deleted_at: i64,
}

pub(super) type ClockKey = (i32, String);

pub(super) fn clock_map(bundle: &PolicyBundle) -> HashMap<ClockKey, Stamp> {
    bundle
        .clocks
        .iter()
        .map(|c| {
            (
                (c.kind, c.item_id.clone()),
                Stamp {
                    updated_at: c.updated_at_unix_ms,
                    lamport: c.lamport,
                    origin: c.origin_device_id.clone(),
                },
            )
        })
        .collect()
}

/// Later edit time wins. The same time uses the higher counter, then the device id.
/// A real time beats a counter-only stamp. Two counter-only stamps follow the counter.
pub(super) fn strictly_newer(challenger: &Stamp, incumbent: &Stamp) -> bool {
    let challenger_time = challenger.updated_at > 0;
    let incumbent_time = incumbent.updated_at > 0;
    if challenger_time && incumbent_time && challenger.updated_at != incumbent.updated_at {
        return challenger.updated_at > incumbent.updated_at;
    }
    if challenger_time && !incumbent_time {
        return true;
    }
    if !challenger_time && incumbent_time {
        return false;
    }
    challenger.lamport > incumbent.lamport
        || (challenger.lamport == incumbent.lamport && challenger.origin > incumbent.origin)
}

/// A delete wins unless the item's edit is strictly newer. Counter-only ties stay deleted.
pub(super) fn tomb_replaces(tomb: &Stamp, item: Option<&Stamp>) -> bool {
    let Some(item) = item else {
        return true;
    };
    if tomb.updated_at <= 0 && item.updated_at <= 0 {
        return tomb.lamport >= item.lamport;
    }
    !strictly_newer(item, tomb)
}

pub(super) fn tomb_map(bundle: &PolicyBundle) -> HashMap<ClockKey, (u64, i64)> {
    bundle
        .tombstones
        .iter()
        .map(|t| {
            (
                (t.kind, t.item_id.clone()),
                (t.lamport, t.deleted_at_unix_ms),
            )
        })
        .collect()
}

fn absorb_items<T: Clone>(
    slots: &mut BTreeMap<String, Slot<T>>,
    kind: ItemKind,
    items: &[T],
    id_of: impl Fn(&T) -> String,
    clocks: &HashMap<ClockKey, Stamp>,
    prefer: &impl Fn(&T, &Stamp, &T, &Stamp) -> Option<bool>,
    tighten: &impl Fn(&mut T, &T),
) {
    let k = i32::from(kind);
    for item in items {
        let id = id_of(item);
        if id.is_empty() {
            continue;
        }
        let stamp = clocks
            .get(&(k, id.clone()))
            .cloned()
            .unwrap_or_else(Stamp::empty);
        let incumbent = slots.get(&id).map(|existing| Stamp {
            updated_at: existing.updated_at,
            lamport: existing.lamport,
            origin: existing.origin.clone(),
        });
        let unstamped =
            stamp.updated_at <= 0 && incumbent.as_ref().is_none_or(|have| have.updated_at <= 0);
        let replace = match (slots.get(&id), incumbent.as_ref()) {
            (Some(existing), Some(have)) => {
                let choice = if unstamped {
                    existing
                        .item
                        .as_ref()
                        .and_then(|kept| prefer(item, &stamp, kept, have))
                } else {
                    None
                };
                choice.unwrap_or_else(|| strictly_newer(&stamp, have))
            }
            (None, _) | (Some(_), None) => true,
        };
        if !replace && unstamped {
            if let Some(slot) = slots.get_mut(&id)
                && let Some(kept) = slot.item.as_mut()
            {
                tighten(kept, item);
            }
            continue;
        }
        if !replace {
            continue;
        }
        let mut chosen = item.clone();
        if unstamped && let Some(previous) = slots.get(&id).and_then(|slot| slot.item.clone()) {
            tighten(&mut chosen, &previous);
        }
        slots.insert(
            id,
            Slot {
                item: Some(chosen),
                lamport: stamp.lamport,
                origin: stamp.origin,
                updated_at: stamp.updated_at,
                deleted_at: 0,
            },
        );
    }
}

fn absorb_tombstones<T>(
    slots: &mut BTreeMap<String, Slot<T>>,
    kind: ItemKind,
    tombs: &HashMap<ClockKey, (u64, i64)>,
) {
    let k = i32::from(kind);
    for ((tk, id), &(lamport, deleted_at)) in tombs {
        if *tk != k || id.is_empty() {
            continue;
        }
        let tomb = Stamp {
            updated_at: deleted_at,
            lamport,
            origin: String::new(),
        };
        let current = slots.get(id).map(|existing| {
            if existing.item.is_some() {
                Stamp {
                    updated_at: existing.updated_at,
                    lamport: existing.lamport,
                    origin: existing.origin.clone(),
                }
            } else {
                Stamp {
                    updated_at: existing.deleted_at,
                    lamport: existing.lamport,
                    origin: String::new(),
                }
            }
        });
        if tomb_replaces(&tomb, current.as_ref()) {
            slots.insert(
                id.clone(),
                Slot {
                    item: None,
                    lamport,
                    origin: String::new(),
                    updated_at: 0,
                    deleted_at,
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_collection<T: Clone>(
    kind: ItemKind,
    local_items: &[T],
    remote_items: &[T],
    id_of: impl Fn(&T) -> String,
    local_clocks: &HashMap<ClockKey, Stamp>,
    remote_clocks: &HashMap<ClockKey, Stamp>,
    local_tombs: &HashMap<ClockKey, (u64, i64)>,
    remote_tombs: &HashMap<ClockKey, (u64, i64)>,
    out_clocks: &mut Vec<ItemClock>,
    out_tombs: &mut Vec<Tombstone>,
) -> Vec<T> {
    merge_collection_with(
        kind,
        local_items,
        remote_items,
        id_of,
        local_clocks,
        remote_clocks,
        local_tombs,
        remote_tombs,
        out_clocks,
        out_tombs,
        |_, _, _, _| None,
        |_, _| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn merge_collection_with<T: Clone>(
    kind: ItemKind,
    local_items: &[T],
    remote_items: &[T],
    id_of: impl Fn(&T) -> String,
    local_clocks: &HashMap<ClockKey, Stamp>,
    remote_clocks: &HashMap<ClockKey, Stamp>,
    local_tombs: &HashMap<ClockKey, (u64, i64)>,
    remote_tombs: &HashMap<ClockKey, (u64, i64)>,
    out_clocks: &mut Vec<ItemClock>,
    out_tombs: &mut Vec<Tombstone>,
    prefer: impl Fn(&T, &Stamp, &T, &Stamp) -> Option<bool>,
    tighten: impl Fn(&mut T, &T),
) -> Vec<T> {
    let mut slots: BTreeMap<String, Slot<T>> = BTreeMap::new();
    absorb_items(
        &mut slots,
        kind,
        local_items,
        &id_of,
        local_clocks,
        &prefer,
        &tighten,
    );
    absorb_items(
        &mut slots,
        kind,
        remote_items,
        &id_of,
        remote_clocks,
        &prefer,
        &tighten,
    );
    absorb_tombstones(&mut slots, kind, local_tombs);
    absorb_tombstones(&mut slots, kind, remote_tombs);

    let mut items = Vec::new();
    let kind_i32 = i32::from(kind);
    for (id, slot) in slots {
        if let Some(item) = slot.item {
            items.push(item);
            if slot.lamport > 0 || !slot.origin.is_empty() || slot.updated_at > 0 {
                out_clocks.push(ItemClock {
                    item_id: id,
                    kind: kind_i32,
                    lamport: slot.lamport,
                    origin_device_id: slot.origin,
                    updated_at_unix_ms: slot.updated_at,
                });
            }
        } else {
            out_tombs.push(Tombstone {
                item_id: id,
                kind: kind_i32,
                lamport: slot.lamport,
                deleted_at_unix_ms: slot.deleted_at,
            });
        }
    }
    items
}

pub(super) fn active_stamp(clocks: &HashMap<ClockKey, Stamp>) -> Stamp {
    clocks
        .get(&(
            i32::from(ItemKind::CommitmentLevel),
            lockin_runtime::lamport::ACTIVE_LEVEL_CLOCK_ID.to_owned(),
        ))
        .cloned()
        .unwrap_or_else(Stamp::empty)
}

pub(super) fn stamp_set(stamp: &Stamp) -> bool {
    stamp.updated_at > 0 || stamp.lamport > 0 || !stamp.origin.is_empty()
}
