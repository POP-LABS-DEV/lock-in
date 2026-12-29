part of 'bundle_merge.dart';

/// True when both bundles carry the same policy, ignoring revision and the
/// order of id-keyed lists, clocks, and tombstones.
bool samePolicyBody(PolicyBundle left, PolicyBundle right) {
  final a = left.deepCopy()..revision = Int64.ZERO;
  final b = right.deepCopy()..revision = Int64.ZERO;
  _sortPolicy(a);
  _sortPolicy(b);
  return a == b;
}

/// Drops phone-only guard rules and phone-skin extensions before a mix or upload.
PolicyBundle portableBundle(PolicyBundle bundle) {
  final copy = bundle.deepCopy();
  final guardIds = copy.flows
      .where((flow) => flow.tags.contains(guardTag))
      .map((flow) => flow.id)
      .toSet();
  final skinIds = copy.extensions
      .where(
        (installed) =>
            installed.hasManifest() &&
            installed.manifest.id.startsWith(phoneSkinPrefix),
      )
      .map((installed) => installed.manifest.id)
      .toSet();
  copy.flows.removeWhere((flow) => flow.tags.contains(guardTag));
  copy.extensions.removeWhere(
    (installed) =>
        installed.hasManifest() &&
        installed.manifest.id.startsWith(phoneSkinPrefix),
  );
  copy.clocks.removeWhere(
    (clock) =>
        (clock.kind == ItemKind.ITEM_KIND_FLOW &&
            guardIds.contains(clock.itemId)) ||
        (clock.kind == ItemKind.ITEM_KIND_EXTENSION &&
            skinIds.contains(clock.itemId)),
  );
  copy.tombstones.removeWhere(
    (tomb) =>
        (tomb.kind == ItemKind.ITEM_KIND_FLOW &&
            guardIds.contains(tomb.itemId)) ||
        (tomb.kind == ItemKind.ITEM_KIND_EXTENSION &&
            skinIds.contains(tomb.itemId)),
  );
  return copy;
}

void _sortPolicy(PolicyBundle bundle) {
  bundle.flows.sort((a, b) => a.id.compareTo(b.id));
  bundle.profiles.sort((a, b) => a.id.compareTo(b.id));
  bundle.extensions.sort((a, b) {
    final aId = a.hasManifest() ? a.manifest.id : '';
    final bId = b.hasManifest() ? b.manifest.id : '';
    return aId.compareTo(bId);
  });
  bundle.upstreams.sort((a, b) => a.id.compareTo(b.id));
  bundle.nightPlans.sort((a, b) => a.id.compareTo(b.id));
  bundle.clocks.sort((a, b) {
    final byKind = a.kind.value.compareTo(b.kind.value);
    if (byKind != 0) return byKind;
    final byId = a.itemId.compareTo(b.itemId);
    if (byId != 0) return byId;
    final byLamport = a.lamport.compareTo(b.lamport);
    if (byLamport != 0) return byLamport;
    final byOrigin = a.originDeviceId.compareTo(b.originDeviceId);
    if (byOrigin != 0) return byOrigin;
    return a.updatedAtUnixMs.compareTo(b.updatedAtUnixMs);
  });
  bundle.tombstones.sort((a, b) {
    final byKind = a.kind.value.compareTo(b.kind.value);
    if (byKind != 0) return byKind;
    final byId = a.itemId.compareTo(b.itemId);
    if (byId != 0) return byId;
    final byLamport = a.lamport.compareTo(b.lamport);
    if (byLamport != 0) return byLamport;
    return a.deletedAtUnixMs.compareTo(b.deletedAtUnixMs);
  });
  if (bundle.hasCategories()) {
    bundle.categories.categories.sort((a, b) => a.id.compareTo(b.id));
  }
  if (bundle.hasCommitment()) {
    bundle.commitment.levels.sort((a, b) => a.id.compareTo(b.id));
  }
  if (bundle.hasApps()) {
    bundle.apps.appLists.sort((a, b) => a.id.compareTo(b.id));
    bundle.apps.essentialAppIds.sort();
    bundle.apps.pinnedOpenAppIds.sort();
    bundle.apps.userOpenAppIds.sort();
    bundle.apps.dismissedOpenAppIds.sort();
  }
  if (bundle.hasContext()) {
    bundle.context.places.sort((a, b) => a.id.compareTo(b.id));
    bundle.context.networks.sort((a, b) => a.id.compareTo(b.id));
    bundle.context.bluetooth.sort((a, b) => a.id.compareTo(b.id));
  }
}
