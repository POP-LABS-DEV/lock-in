import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const instagramExtensionId = 'lock-in.extension.social.instagram';
const instagramAppId = 'com.instagram.android';

bool isSocialExtension(String extensionId) =>
    extensionId.startsWith('lock-in.extension.social.');

SocialAppPackOption? socialPackForTarget(
  List<SocialAppPackOption> packs, {
  String? extensionId,
  String? appId,
}) {
  if (extensionId != null && extensionId.isNotEmpty) {
    for (final pack in packs) {
      if (pack.extensionId == extensionId) return pack;
    }
  }
  if (appId != null && appId.isNotEmpty) {
    for (final pack in packs) {
      if (pack.appIds.contains(appId)) return pack;
    }
  }
  return null;
}

/// Extension that owns in-app surfaces for [target], when one is known.
String? surfaceExtensionFor(
  BasicTargetItem target,
  List<SocialAppPackOption> packs,
) {
  final pack = socialPackForTarget(
    packs,
    extensionId: target.extensionId,
    appId: target.id,
  );
  if (pack != null) return pack.extensionId;
  final extensionId = target.extensionId;
  if (extensionId != null && isSocialExtension(extensionId)) return extensionId;
  if (target.id == instagramAppId) return instagramExtensionId;
  return null;
}

({String key, String label}) surfaceIdentity(
  String raw,
  SocialAppPackOption? pack,
) {
  final trimmed = raw.trim();
  if (pack != null) {
    for (final surface in pack.surfaces) {
      if (surface.key == trimmed || surface.label == trimmed) {
        return (key: surface.key, label: surface.label);
      }
    }
  }
  final key = trimmed.toLowerCase().replaceAll(RegExp(r'\s+'), '_');
  if (trimmed.contains(' ') || trimmed != trimmed.toLowerCase()) {
    return (key: key, label: trimmed.isEmpty ? key : trimmed);
  }
  return (key: key, label: surfaceDisplayLabel(key));
}

List<String> surfaceKeysFor(SocialAppPackOption pack, List<String> selected) {
  final keys = <String>[];
  for (final raw in selected) {
    final key = surfaceIdentity(raw, pack).key;
    if (key.isNotEmpty && !keys.contains(key)) keys.add(key);
  }
  return keys;
}

SelectorRef surfaceSelector({
  required String extensionId,
  required String raw,
  List<SocialAppPackOption> packs = const [],
  SelectorRef? existing,
}) {
  final pack = socialPackForTarget(packs, extensionId: extensionId);
  final identity = surfaceIdentity(raw, pack);
  if (existing != null &&
      existing.kind == 'surface' &&
      existing.extensionId == extensionId &&
      (existing.key == identity.key ||
          existing.label == identity.label ||
          existing.key == raw ||
          existing.label == raw)) {
    return existing.deepCopy()
      ..extensionId = extensionId
      ..kind = 'surface'
      ..key = identity.key
      ..label = identity.label;
  }
  return SelectorRef(
    extensionId: extensionId,
    kind: 'surface',
    key: identity.key,
    label: identity.label,
  );
}

/// Fills surface choices from any enabled social pack that covers [target].
BasicTargetItem enrichBasicTarget(
  BasicTargetItem target,
  List<SocialAppPackOption> packs, {
  Uint8List? icon,
}) {
  final pack = socialPackForTarget(
    packs,
    extensionId: target.extensionId,
    appId: target.id,
  );
  final iconBytes = target.iconBytes ?? icon;
  if (pack == null) {
    if (iconBytes == target.iconBytes) return target;
    return target.copyWith(iconBytes: iconBytes);
  }
  final selected = [...target.selectedSurfaces];
  if (target.kind == 'surface' &&
      target.id.isNotEmpty &&
      !pack.appIds.contains(target.id) &&
      !selected.contains(target.id)) {
    selected.add(target.id);
  }
  final keys = surfaceKeysFor(pack, selected);
  final appId = pack.appIds.contains(target.id)
      ? target.id
      : (pack.appIds.isNotEmpty ? pack.appIds.first : target.id);
  final label = target.kind == 'surface' || target.label.contains(':')
      ? (pack.displayName.isEmpty ? target.label : pack.displayName)
      : (target.label.isEmpty ? pack.displayName : target.label);
  return target.copyWith(
    id: appId,
    label: label,
    kind: 'app',
    iconBytes: iconBytes,
    availableSurfaces: [for (final surface in pack.surfaces) surface.label],
    selectedSurfaces: keys,
    inAppBlocking: target.inAppBlocking || keys.isNotEmpty,
    extensionId: pack.extensionId,
  );
}

/// Turns picker rows into basic targets, carrying surface picks onto the app.
List<BasicTargetItem> pickedToBasicTargets({
  required List<RuleTarget> picked,
  required List<BasicTargetItem> current,
  required List<SocialAppPackOption> socialPacks,
  Map<String, Uint8List> icons = const {},
}) {
  final apps = <RuleTarget>[];
  final surfaces = <RuleTarget>[];
  for (final target in picked) {
    final pack = target.kind == 'surface'
        ? socialPackForTarget(socialPacks, extensionId: target.extensionId)
        : null;
    if (pack != null) {
      surfaces.add(target);
    } else {
      apps.add(target);
    }
  }

  final items = <BasicTargetItem>[];
  for (final target in apps) {
    final id = target.package.isNotEmpty ? target.package : target.name;
    final previous = current.where((item) => item.id == id).firstOrNull;
    final pack = socialPackForTarget(
      socialPacks,
      extensionId: target.extensionId,
      appId: id,
    );
    final kept = previous?.selectedSurfaces ?? const <String>[];
    final keys = pack == null ? kept : surfaceKeysFor(pack, kept);
    items.add(
      BasicTargetItem(
        id: id,
        label: target.name,
        kind: target.kind.isNotEmpty ? target.kind : 'app',
        subtitle: previous?.subtitle ?? '',
        iconBytes: target.image ?? icons[id] ?? previous?.iconBytes,
        availableSurfaces: pack == null
            ? (previous?.availableSurfaces ?? const <String>[])
            : [for (final surface in pack.surfaces) surface.label],
        selectedSurfaces: keys,
        inAppBlocking: previous?.inAppBlocking ?? false,
        extensionId:
            pack?.extensionId ??
            (target.extensionId.isNotEmpty
                ? target.extensionId
                : previous?.extensionId),
        platformLabel: previous?.platformLabel ?? '',
        badgeColor: previous?.badgeColor,
      ),
    );
  }

  for (final surface in surfaces) {
    final pack = socialPackForTarget(
      socialPacks,
      extensionId: surface.extensionId,
    );
    if (pack == null) continue;
    final raw = surface.package.isNotEmpty ? surface.package : surface.name;
    final key = surfaceIdentity(raw, pack).key;
    if (key.isEmpty) continue;
    final parentIndex = items.indexWhere(
      (item) =>
          item.extensionId == pack.extensionId || pack.appIds.contains(item.id),
    );
    if (parentIndex >= 0) {
      final parent = items[parentIndex];
      final selected = [...parent.selectedSurfaces];
      if (!selected.contains(key)) selected.add(key);
      items[parentIndex] = parent.copyWith(
        inAppBlocking: true,
        selectedSurfaces: selected,
        extensionId: pack.extensionId,
        availableSurfaces: [for (final choice in pack.surfaces) choice.label],
      );
      continue;
    }
    final appId = pack.appIds.isNotEmpty ? pack.appIds.first : pack.extensionId;
    final previous = current
        .where(
          (item) => item.id == appId || item.extensionId == pack.extensionId,
        )
        .firstOrNull;
    final selected = <String>[];
    for (final existing in previous?.selectedSurfaces ?? const <String>[]) {
      final resolved = surfaceIdentity(existing, pack).key;
      if (resolved.isNotEmpty && !selected.contains(resolved)) {
        selected.add(resolved);
      }
    }
    if (!selected.contains(key)) selected.add(key);
    items.add(
      BasicTargetItem(
        id: appId,
        label: pack.displayName.isEmpty ? surface.name : pack.displayName,
        kind: 'app',
        iconBytes: icons[appId] ?? previous?.iconBytes,
        availableSurfaces: [for (final choice in pack.surfaces) choice.label],
        selectedSurfaces: selected,
        inAppBlocking: true,
        extensionId: pack.extensionId,
      ),
    );
  }
  return items;
}

/// Folds social surface selectors into their parent app target.
void absorbSocialSurfaces(
  List<BasicTargetItem> targets,
  Map<String, List<SelectorRef>> byExtension,
  List<SocialAppPackOption> packs,
) {
  for (final entry in byExtension.entries) {
    final pack = socialPackForTarget(packs, extensionId: entry.key);
    final appId = pack != null && pack.appIds.isNotEmpty
        ? pack.appIds.first
        : (entry.key == instagramExtensionId ? instagramAppId : entry.key);
    final label = pack != null && pack.displayName.isNotEmpty
        ? pack.displayName
        : (entry.key == instagramExtensionId ? 'Instagram' : entry.key);
    final keys = <String>[];
    for (final selector in entry.value) {
      final raw = selector.key.isNotEmpty ? selector.key : selector.label;
      final key = surfaceIdentity(raw, pack).key;
      if (key.isNotEmpty && !keys.contains(key)) keys.add(key);
    }
    if (keys.isEmpty) continue;
    final index = targets.indexWhere(
      (target) =>
          target.id == appId ||
          target.extensionId == entry.key ||
          (pack != null && pack.appIds.contains(target.id)),
    );
    final labels = pack == null
        ? const <String>[]
        : [for (final surface in pack.surfaces) surface.label];
    if (index >= 0) {
      final current = targets[index];
      final merged = [...current.selectedSurfaces];
      for (final key in keys) {
        if (!merged.contains(key)) merged.add(key);
      }
      targets[index] = current.copyWith(
        kind: 'app',
        extensionId: entry.key,
        selectedSurfaces: merged,
        inAppBlocking: true,
        availableSurfaces: labels.isEmpty ? current.availableSurfaces : labels,
      );
    } else {
      targets.insert(
        0,
        BasicTargetItem(
          id: appId,
          label: label,
          kind: 'app',
          inAppBlocking: true,
          selectedSurfaces: keys,
          availableSurfaces: labels,
          extensionId: entry.key,
          badgeColor: _socialBadgeColor(entry.key),
        ),
      );
    }
  }
}

int? _socialBadgeColor(String extensionId) {
  return switch (extensionId) {
    instagramExtensionId => 0xFFDC2743,
    'lock-in.extension.social.youtube' => 0xFFFF0033,
    'lock-in.extension.social.discord' => 0xFF5865F2,
    _ => null,
  };
}
