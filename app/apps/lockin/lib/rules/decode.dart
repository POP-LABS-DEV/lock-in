import 'package:flutter/foundation.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

PolicyBundle decodeBundle(Uint8List bytes) {
  if (bytes.isEmpty) return PolicyBundle();
  try {
    return PolicyBundle.fromBuffer(bytes);
  } catch (e) {
    debugPrint('decodeBundle parse error: $e (${bytes.length} bytes)');
    throw FormatException('Policy bundle could not be parsed ($e)');
  }
}

AlarmPlans decodeAlarms(Uint8List bytes) {
  if (bytes.isEmpty) return AlarmPlans();
  try {
    return AlarmPlans.fromBuffer(bytes);
  } catch (e) {
    debugPrint('decodeAlarms parse error: $e (${bytes.length} bytes)');
    return AlarmPlans();
  }
}

InstalledApps decodeApps(Uint8List bytes) {
  if (bytes.isEmpty) return InstalledApps();
  try {
    return InstalledApps.fromBuffer(bytes);
  } catch (e) {
    // Handle protobuf parsing errors (e.g., "end-group tag did not match expected tag")
    // which can occur due to data corruption or schema drift. Return empty to keep UI functional.
    debugPrint('decodeApps parse error: $e (${bytes.length} bytes)');
    return InstalledApps();
  }
}

/// Extracts surface targets (YouTube Shorts, Instagram Reels, etc.) from SurfacesConfig.
List<RuleTarget> extractSurfaces(PolicyBundle bundle) {
  final surfaces = <RuleTarget>[];
  if (bundle.hasSurfaces()) {
    for (final def in bundle.surfaces.definitions) {
      for (
        var i = 0;
        i < def.webHosts.length && i < def.webPathPrefixes.length;
        i++
      ) {
        surfaces.add(
          RuleTarget(
            name: def.displayName,
            package: '${def.webHosts[i]}${def.webPathPrefixes[i]}',
            detail: '${def.webHosts[i]}${def.webPathPrefixes[i]}',
            kind: 'host',
            icon: targetIconFor(
              kind: 'surface',
              id: def.id,
              title: def.displayName,
            ),
          ),
        );
      }
    }
  }
  return surfaces;
}

/// Extracts category targets (blocklist subscriptions + detection categories) from the bundle.
List<RuleTarget> extractCategories(PolicyBundle bundle) {
  final targets = <RuleTarget>[];
  // Blocklist subscriptions
  if (bundle.hasWeb()) {
    for (final list in bundle.web.lists) {
      final name = list.title.isNotEmpty ? list.title : list.id;
      targets.add(
        RuleTarget(
          name: name,
          package: list.id,
          detail: 'Blocklist: $name (${list.hostCount} hosts)',
          kind: 'list',
          icon: targetIconFor(kind: 'list', id: list.id, title: name),
        ),
      );
    }
  }
  const listPrefix = 'lock-in.extension.list.';
  for (final installed in bundle.extensions) {
    if (!installed.hasManifest()) continue;
    final manifest = installed.manifest;
    if (!manifest.id.startsWith(listPrefix)) continue;
    final slug = manifest.id.substring(listPrefix.length);
    if (slug.isEmpty) continue;
    final already = targets.any(
      (target) =>
          target.kind == 'list' &&
          (target.id == slug || target.extensionId == manifest.id),
    );
    if (already) continue;
    final name = manifest.displayName.isEmpty ? slug : manifest.displayName;
    targets.add(
      RuleTarget(
        name: name,
        package: slug,
        detail: manifest.description.isEmpty
            ? 'Site list'
            : manifest.description,
        kind: 'list',
        icon: targetIconFor(
          kind: 'list',
          id: slug,
          title: name,
          extensionId: manifest.id,
        ),
        extensionId: manifest.id,
      ),
    );
  }
  // Detection categories
  if (bundle.hasCategories()) {
    for (final cat in bundle.categories.categories) {
      targets.add(
        RuleTarget(
          name: cat.displayName,
          package: cat.id,
          detail: 'Category: ${cat.displayName}',
          kind: 'category',
          icon: targetIconFor(
            kind: 'category',
            id: cat.id,
            title: cat.displayName,
          ),
        ),
      );
    }
  }
  return targets;
}

/// Screen-watch toggles and cutoffs from [PolicyBundle.categories].
List<ViceCategoryInfo> extractViceCategories(PolicyBundle bundle) {
  if (!bundle.hasCategories()) return const [];
  return [
    for (final cat in bundle.categories.categories)
      ViceCategoryInfo(
        id: cat.id,
        displayName: cat.displayName.isEmpty ? cat.id : cat.displayName,
        description: cat.description,
        defaultCutoff: cat.threshold,
        isAdult: cat.id == 'adult',
        cutoffVariesByApp:
            cat.appWhitelist.isNotEmpty || cat.appBlacklist.isNotEmpty,
      ),
  ];
}
