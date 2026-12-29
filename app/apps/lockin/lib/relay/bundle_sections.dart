part of 'bundle_merge.dart';

T? _mergeSection<T extends GeneratedMessage>(
  String id,
  T? local,
  T? remote,
  Map<_Key, _Stamp> localClocks,
  Map<_Key, _Stamp> remoteClocks,
  Map<_Key, (int, int)> localTombs,
  Map<_Key, (int, int)> remoteTombs,
  List<ItemClock> clocks,
  List<Tombstone> tombstones,
) {
  final localBytes = local?.writeToBuffer() ?? const <int>[];
  final remoteBytes = remote?.writeToBuffer() ?? const <int>[];
  final key = (ItemKind.ITEM_KIND_SECTION.value, id);
  final localStamp = localClocks[key] ?? const _Stamp.empty();
  final remoteStamp = remoteClocks[key] ?? const _Stamp.empty();
  var side = _Side.absent;
  var stamp = const _Stamp.empty();
  if (localBytes.isNotEmpty) {
    side = _Side.local;
    stamp = localStamp;
  }
  if (remoteBytes.isNotEmpty) {
    final replace =
        side == _Side.absent ||
        (side == _Side.local &&
            (_strictlyNewer(remoteStamp, stamp) ||
                (!_stampSet(stamp) &&
                    !_stampSet(remoteStamp) &&
                    !_sameBytes(remoteBytes, localBytes) &&
                    _bytesNewer(remoteBytes, localBytes))));
    if (replace) {
      side = _Side.remote;
      stamp = remoteStamp;
    }
  }
  final itemStamp = side == _Side.absent ? null : stamp;
  (int, int)? deleted;
  for (final tombs in [localTombs, remoteTombs]) {
    final hit = tombs[key];
    if (hit == null) continue;
    final tomb = _Stamp(hit.$2, hit.$1, '');
    final current = deleted == null ? null : _Stamp(deleted.$2, deleted.$1, '');
    if (_tombReplaces(tomb, current ?? itemStamp)) {
      deleted = hit;
    }
  }
  if (deleted != null) {
    tombstones.add(
      Tombstone(
        itemId: id,
        kind: ItemKind.ITEM_KIND_SECTION,
        lamport: Int64(deleted.$1),
        deletedAtUnixMs: Int64(deleted.$2),
      ),
    );
    return null;
  }
  final T? value = switch (side) {
    _Side.absent => null,
    _Side.local => local!.deepCopy(),
    _Side.remote => remote!.deepCopy(),
  };
  if (value != null) {
    _emitClock(clocks, ItemKind.ITEM_KIND_SECTION, id, stamp);
  }
  return value;
}

List<String> _mergeIds(
  String prefix,
  List<String> local,
  List<String> remote,
  Map<_Key, _Stamp> localClocks,
  Map<_Key, _Stamp> remoteClocks,
  Map<_Key, (int, int)> localTombs,
  Map<_Key, (int, int)> remoteTombs,
  List<ItemClock> clocks,
  List<Tombstone> tombstones,
) {
  final kind = ItemKind.ITEM_KIND_ENTRY.value;
  final needle = '$prefix:';
  final ids = <String>{
    for (final id in local)
      if (id.isNotEmpty) id,
    for (final id in remote)
      if (id.isNotEmpty) id,
  };
  for (final tombs in [localTombs, remoteTombs]) {
    for (final key in tombs.keys) {
      if (key.$1 != kind || !key.$2.startsWith(needle)) continue;
      final bare = key.$2.substring(needle.length);
      if (bare.isNotEmpty) ids.add(bare);
    }
  }
  final sorted = ids.toList()..sort();
  final kept = <String>[];
  for (final id in sorted) {
    final keyId = _entryId(prefix, id);
    final key = (kind, keyId);
    _Stamp? present;
    if (local.contains(id)) {
      present = localClocks[key] ?? const _Stamp.empty();
    }
    if (remote.contains(id)) {
      final stamp = remoteClocks[key] ?? const _Stamp.empty();
      if (present == null || _strictlyNewer(stamp, present)) present = stamp;
    }
    (int, int)? deleted;
    for (final tombs in [localTombs, remoteTombs]) {
      final hit = tombs[key];
      if (hit == null) continue;
      final tomb = _Stamp(hit.$2, hit.$1, '');
      final current = deleted == null
          ? null
          : _Stamp(deleted.$2, deleted.$1, '');
      if (_tombReplaces(tomb, current ?? present)) deleted = hit;
    }
    if (deleted != null) {
      tombstones.add(
        Tombstone(
          itemId: keyId,
          kind: ItemKind.ITEM_KIND_ENTRY,
          lamport: Int64(deleted.$1),
          deletedAtUnixMs: Int64(deleted.$2),
        ),
      );
      continue;
    }
    if (present != null) {
      _emitClock(clocks, ItemKind.ITEM_KIND_ENTRY, keyId, present);
      kept.add(id);
    }
  }
  return kept;
}

ContextConfig? _mergeContext(
  PolicyBundle local,
  PolicyBundle remote,
  Map<_Key, _Stamp> localClocks,
  Map<_Key, _Stamp> remoteClocks,
  Map<_Key, (int, int)> localTombs,
  Map<_Key, (int, int)> remoteTombs,
  List<ItemClock> clocks,
  List<Tombstone> tombstones,
) {
  if (!local.hasContext() && !remote.hasContext()) return null;
  final base =
      _mergeSection(
        sectionContext,
        local.hasContext() ? _contextScalar(local.context) : null,
        remote.hasContext() ? _contextScalar(remote.context) : null,
        localClocks,
        remoteClocks,
        localTombs,
        remoteTombs,
        clocks,
        tombstones,
      ) ??
      ContextConfig();
  base.places
    ..clear()
    ..addAll(
      _collect(
        ItemKind.ITEM_KIND_ENTRY,
        local.context.places,
        remote.context.places,
        (place) => _entryId(entryPlace, place.id),
        localClocks,
        remoteClocks,
        localTombs,
        remoteTombs,
        clocks,
        tombstones,
      ),
    );
  base.networks
    ..clear()
    ..addAll(
      _collect(
        ItemKind.ITEM_KIND_ENTRY,
        local.context.networks,
        remote.context.networks,
        (network) => _entryId(entryNetwork, network.id),
        localClocks,
        remoteClocks,
        localTombs,
        remoteTombs,
        clocks,
        tombstones,
      ),
    );
  base.bluetooth
    ..clear()
    ..addAll(
      _collect(
        ItemKind.ITEM_KIND_ENTRY,
        local.context.bluetooth,
        remote.context.bluetooth,
        (device) => _entryId(entryBluetooth, device.id),
        localClocks,
        remoteClocks,
        localTombs,
        remoteTombs,
        clocks,
        tombstones,
      ),
    );
  return base;
}

Commitment _mergeCommitment({
  required PolicyBundle local,
  required PolicyBundle remote,
  required List<CommitmentLevel> levels,
  required bool remoteWins,
  required Map<_Key, _Stamp> localClocks,
  required Map<_Key, _Stamp> remoteClocks,
  required List<ItemClock> clocks,
}) {
  final commitment = Commitment(levels: levels);
  final localActive = local.commitment.activeLevelId;
  final remoteActive = remote.commitment.activeLevelId;
  final localRank = _levelRank(commitment, localActive);
  final remoteRank = _levelRank(commitment, remoteActive);
  final localStamp = _activeStamp(localClocks);
  final remoteStamp = _activeStamp(remoteClocks);
  final picked = _pickActive(
    localActive: localActive,
    remoteActive: remoteActive,
    localRank: localRank,
    remoteRank: remoteRank,
    localStamp: localStamp,
    remoteStamp: remoteStamp,
  );
  commitment.activeLevelId = picked.$1;
  _emitClock(
    clocks,
    ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
    activeLevelClockId,
    picked.$2,
  );
  final pending = _keptPending(
    commitment,
    localActive,
    remoteActive,
    local.commitment.hasPending() ? local.commitment.pending : null,
    remote.commitment.hasPending() ? remote.commitment.pending : null,
  );
  if (pending != null) commitment.pending = pending;
  final decommission = _pick(
    local.commitment.hasPendingDecommission(),
    local.commitment.pendingDecommission,
    remote.commitment.hasPendingDecommission(),
    remote.commitment.pendingDecommission,
    remoteWins,
  );
  if (decommission != null) {
    commitment.pendingDecommission = decommission.deepCopy();
  }
  final activation = _mergeActivation(
    local.commitment.hasPendingActivation()
        ? local.commitment.pendingActivation
        : null,
    remote.commitment.hasPendingActivation()
        ? remote.commitment.pendingActivation
        : null,
    remoteWins,
  );
  if (_levelRank(commitment, commitment.activeLevelId) == 0 &&
      activation != null) {
    commitment.pendingActivation = activation.deepCopy();
  }
  return commitment;
}

T? _pick<T>(
  bool localHas,
  T localValue,
  bool remoteHas,
  T remoteValue,
  bool remoteWins,
) {
  if (remoteWins) {
    return remoteHas ? remoteValue : (localHas ? localValue : null);
  }
  return localHas ? localValue : (remoteHas ? remoteValue : null);
}

/// The later [PendingActivation.updatedAtUnixMs] wins, including a cancel.
PendingActivation? _mergeActivation(
  PendingActivation? local,
  PendingActivation? remote,
  bool remoteWins,
) {
  if (local == null) return remote;
  if (remote == null) return local;
  final cmp = remote.updatedAtUnixMs.compareTo(local.updatedAtUnixMs);
  if (cmp == 0) return remoteWins ? remote : local;
  return cmp > 0 ? remote : local;
}

int _levelRank(Commitment commitment, String levelId) {
  for (final level in commitment.levels) {
    if (level.id == levelId) return level.rank;
  }
  return 0;
}

AppsConfig _appsScalars(AppsConfig apps) {
  final copy = apps.deepCopy()
    ..appLists.clear()
    ..essentialAppIds.clear()
    ..pinnedOpenAppIds.clear()
    ..userOpenAppIds.clear()
    ..dismissedOpenAppIds.clear();
  return copy;
}

ContextConfig _contextScalar(ContextConfig context) =>
    ContextConfig(speedSustainSeconds: context.speedSustainSeconds);

String _entryId(String prefix, String id) => id.isEmpty ? '' : '$prefix:$id';

bool _sameBytes(List<int> left, List<int> right) {
  if (left.length != right.length) return false;
  for (var i = 0; i < left.length; i++) {
    if (left[i] != right[i]) return false;
  }
  return true;
}

bool _bytesNewer(List<int> remote, List<int> local) {
  final n = remote.length < local.length ? remote.length : local.length;
  for (var i = 0; i < n; i++) {
    if (remote[i] != local[i]) return remote[i] > local[i];
  }
  return remote.length > local.length;
}
