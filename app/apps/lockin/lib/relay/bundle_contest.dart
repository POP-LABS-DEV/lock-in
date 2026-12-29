part of 'bundle_merge.dart';

typedef _Key = (int, String);

class _Stamp {
  const _Stamp(this.updatedAt, this.lamport, this.origin);

  const _Stamp.empty() : updatedAt = 0, lamport = 0, origin = '';

  final int updatedAt;
  final int lamport;
  final String origin;
}

class _Slot<T> {
  _Slot({
    required this.item,
    required this.lamport,
    required this.origin,
    required this.updatedAt,
    required this.deletedAt,
  });

  final T? item;
  final int lamport;
  final String origin;
  final int updatedAt;
  final int deletedAt;
}

enum _Side { absent, local, remote }

/// Later edit time wins. The same time uses the higher counter, then the device id.
/// A real time beats a counter-only stamp. Two counter-only stamps follow the counter.
bool _strictlyNewer(_Stamp challenger, _Stamp incumbent) {
  final challengerTime = challenger.updatedAt > 0;
  final incumbentTime = incumbent.updatedAt > 0;
  if (challengerTime &&
      incumbentTime &&
      challenger.updatedAt != incumbent.updatedAt) {
    return challenger.updatedAt > incumbent.updatedAt;
  }
  if (challengerTime && !incumbentTime) return true;
  if (!challengerTime && incumbentTime) return false;
  return challenger.lamport > incumbent.lamport ||
      (challenger.lamport == incumbent.lamport &&
          challenger.origin.compareTo(incumbent.origin) > 0);
}

/// A delete wins unless the item's edit is strictly newer. Counter-only ties stay deleted.
bool _tombReplaces(_Stamp tomb, _Stamp? item) {
  if (item == null) return true;
  if (tomb.updatedAt <= 0 && item.updatedAt <= 0) {
    return tomb.lamport >= item.lamport;
  }
  return !_strictlyNewer(item, tomb);
}

bool _stampSet(_Stamp stamp) =>
    stamp.updatedAt > 0 || stamp.lamport > 0 || stamp.origin.isNotEmpty;

Map<_Key, _Stamp> _clockMap(PolicyBundle bundle) => {
  for (final clock in bundle.clocks)
    (clock.kind.value, clock.itemId): _Stamp(
      clock.updatedAtUnixMs.toInt(),
      clock.lamport.toInt(),
      clock.originDeviceId,
    ),
};

Map<_Key, (int, int)> _tombMap(PolicyBundle bundle) => {
  for (final tomb in bundle.tombstones)
    (tomb.kind.value, tomb.itemId): (
      tomb.lamport.toInt(),
      tomb.deletedAtUnixMs.toInt(),
    ),
};

_Stamp _activeStamp(Map<_Key, _Stamp> clocks) =>
    clocks[(ItemKind.ITEM_KIND_COMMITMENT_LEVEL.value, activeLevelClockId)] ??
    const _Stamp.empty();

void _emitClock(
  List<ItemClock> clocks,
  ItemKind kind,
  String id,
  _Stamp stamp,
) {
  if (!_stampSet(stamp)) return;
  clocks.add(
    ItemClock(
      itemId: id,
      kind: kind,
      lamport: Int64(stamp.lamport),
      originDeviceId: stamp.origin,
      updatedAtUnixMs: Int64(stamp.updatedAt),
    ),
  );
}

List<T> _collect<T extends GeneratedMessage>(
  ItemKind kind,
  List<T> localItems,
  List<T> remoteItems,
  String Function(T) idOf,
  Map<_Key, _Stamp> localClocks,
  Map<_Key, _Stamp> remoteClocks,
  Map<_Key, (int, int)> localTombs,
  Map<_Key, (int, int)> remoteTombs,
  List<ItemClock> clocks,
  List<Tombstone> tombstones, {
  bool? Function(T candidate, _Stamp cand, T existing, _Stamp exist)? prefer,
  void Function(T kept, T other)? tighten,
}) {
  final slots = <String, _Slot<T>>{};
  _absorbItems(
    slots,
    kind,
    localItems,
    idOf,
    localClocks,
    prefer: prefer,
    tighten: tighten,
  );
  _absorbItems(
    slots,
    kind,
    remoteItems,
    idOf,
    remoteClocks,
    prefer: prefer,
    tighten: tighten,
  );
  _absorbTombs(slots, kind, localTombs);
  _absorbTombs(slots, kind, remoteTombs);
  final items = <T>[];
  final ids = slots.keys.toList()..sort();
  for (final id in ids) {
    final slot = slots[id]!;
    final item = slot.item;
    if (item != null) {
      items.add(item);
      _emitClock(
        clocks,
        kind,
        id,
        _Stamp(slot.updatedAt, slot.lamport, slot.origin),
      );
    } else {
      tombstones.add(
        Tombstone(
          itemId: id,
          kind: kind,
          lamport: Int64(slot.lamport),
          deletedAtUnixMs: Int64(slot.deletedAt),
        ),
      );
    }
  }
  return items;
}

void _absorbItems<T extends GeneratedMessage>(
  Map<String, _Slot<T>> slots,
  ItemKind kind,
  List<T> items,
  String Function(T) idOf,
  Map<_Key, _Stamp> clocks, {
  bool? Function(T candidate, _Stamp cand, T existing, _Stamp exist)? prefer,
  void Function(T kept, T other)? tighten,
}) {
  for (final item in items) {
    final id = idOf(item);
    if (id.isEmpty) continue;
    final stamp = clocks[(kind.value, id)] ?? const _Stamp.empty();
    final have = slots[id];
    if (have == null) {
      slots[id] = _Slot(
        item: item.deepCopy(),
        lamport: stamp.lamport,
        origin: stamp.origin,
        updatedAt: stamp.updatedAt,
        deletedAt: 0,
      );
      continue;
    }
    final incumbent = _Stamp(have.updatedAt, have.lamport, have.origin);
    final unstamped = stamp.updatedAt <= 0 && incumbent.updatedAt <= 0;
    final kept = have.item;
    final choice = unstamped && prefer != null && kept != null
        ? prefer(item, stamp, kept, incumbent)
        : null;
    final replace = choice ?? _strictlyNewer(stamp, incumbent);
    if (!replace) {
      if (unstamped && tighten != null && kept != null) {
        tighten(kept, item);
      }
      continue;
    }
    final chosen = item.deepCopy();
    if (unstamped && tighten != null && kept != null) {
      tighten(chosen, kept);
    }
    slots[id] = _Slot(
      item: chosen,
      lamport: stamp.lamport,
      origin: stamp.origin,
      updatedAt: stamp.updatedAt,
      deletedAt: 0,
    );
  }
}

void _absorbTombs<T>(
  Map<String, _Slot<T>> slots,
  ItemKind kind,
  Map<_Key, (int, int)> tombs,
) {
  for (final MapEntry(key: (k, id), value: (lamport, deletedAt))
      in tombs.entries) {
    if (k != kind.value || id.isEmpty) continue;
    final tomb = _Stamp(deletedAt, lamport, '');
    final have = slots[id];
    final current = have == null
        ? null
        : have.item != null
        ? _Stamp(have.updatedAt, have.lamport, have.origin)
        : _Stamp(have.deletedAt, have.lamport, '');
    if (_tombReplaces(tomb, current)) {
      slots[id] = _Slot(
        item: null,
        lamport: lamport,
        origin: '',
        updatedAt: 0,
        deletedAt: deletedAt,
      );
    }
  }
}
