import 'dart:convert';
import 'dart:io' as io;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const serviceCatalogAsset = 'assets/services.json';

/// One cross-platform service entry from `catalog/services.json` unifying Android apps,
/// Linux desktop apps, and web hosts so selecting e.g. "YouTube" enforces everywhere.
class CrossPlatformService {
  const CrossPlatformService({
    required this.id,
    required this.label,
    required this.icon,
    required this.category,
    required this.androidPackages,
    required this.linuxApps,
    required this.iosBundleIds,
    required this.webHosts,
    required this.aliases,
  });

  final String id;
  final String label;
  final String icon;
  final String category;
  final List<String> androidPackages;
  final List<String> linuxApps;
  final List<String> iosBundleIds;
  final List<String> webHosts;
  final List<String> aliases;

  bool matches(String query) {
    final q = query.trim().toLowerCase();
    if (q.isEmpty) return false;
    return id.toLowerCase() == q ||
        label.toLowerCase() == q ||
        aliases.any((a) => a.toLowerCase() == q) ||
        androidPackages.any((p) => p.toLowerCase() == q) ||
        linuxApps.any((a) => a.toLowerCase() == q) ||
        iosBundleIds.any((b) => b.toLowerCase() == q) ||
        webHosts.any((h) => h.toLowerCase() == q);
  }

  /// Expands this service into selectors covering Android apps, Linux apps, and web domains.
  List<SelectorRef> toSelectors() => [
    for (final app in androidPackages)
      SelectorRef(
        extensionId: 'lockin.builtin.apps',
        kind: 'app',
        key: app,
        label: label,
      ),
    for (final app in linuxApps)
      SelectorRef(
        extensionId: 'lockin.builtin.apps',
        kind: 'app',
        key: app,
        label: label,
      ),
    for (final host in webHosts)
      SelectorRef(
        extensionId: 'lockin.builtin.web',
        kind: 'host',
        key: host,
        label: label,
      ),
  ];

  /// Expands this service into UI [RuleTarget]s covering Android, Linux, and Web.
  List<RuleTarget> toRuleTargets() {
    final appIcon = icon.isEmpty
        ? Icons.apps_outlined
        : PopularTargets.iconNamed(icon);
    return [
      for (final pkg in androidPackages)
        RuleTarget(
          name: label,
          package: pkg,
          detail: pkg,
          icon: appIcon,
          kind: 'app',
          extensionId: 'lockin.builtin.apps',
        ),
      for (final app in linuxApps)
        RuleTarget(
          name: label,
          package: app,
          detail: app,
          icon: appIcon,
          kind: 'app',
          extensionId: 'lockin.builtin.apps',
        ),
      for (final host in webHosts)
        RuleTarget(
          name: label,
          package: host,
          detail: host,
          icon: Icons.language_outlined,
          kind: 'host',
          extensionId: 'lockin.builtin.web',
        ),
    ];
  }
}

List<CrossPlatformService> parseServiceCatalog(String text) {
  final decoded = jsonDecode(text);
  if (decoded is! Map) return const [];
  final list = decoded['services'];
  if (list is! List) return const [];
  final out = <CrossPlatformService>[];
  for (final item in list) {
    if (item is! Map) continue;
    final id = '${item['id'] ?? ''}'.trim();
    final label = '${item['label'] ?? item['name'] ?? ''}'.trim();
    if (id.isEmpty || label.isEmpty) continue;
    List<String> strList(Object? raw) => raw is List
        ? [
            for (final v in raw)
              if (v is String && v.isNotEmpty) v,
          ]
        : const [];
    out.add(
      CrossPlatformService(
        id: id,
        label: label,
        icon: '${item['icon'] ?? ''}'.trim(),
        category: '${item['category'] ?? ''}'.trim(),
        androidPackages: strList(item['android_packages']),
        linuxApps: strList(item['linux_apps']),
        iosBundleIds: strList(item['ios_bundle_ids']),
        webHosts: strList(item['web_hosts']),
        aliases: strList(item['aliases']),
      ),
    );
  }
  return out;
}

CrossPlatformService? findService(
  List<CrossPlatformService> services,
  String query,
) {
  for (final service in services) {
    if (service.matches(query)) return service;
  }
  return null;
}

Future<List<CrossPlatformService>> loadServiceCatalog() async {
  for (final path in const [
    '../../../catalog/services.json',
    'catalog/services.json',
  ]) {
    final file = io.File(path);
    if (!file.existsSync()) continue;
    return parseServiceCatalog(file.readAsStringSync());
  }
  try {
    return parseServiceCatalog(
      await rootBundle.loadString(serviceCatalogAsset),
    );
  } catch (_) {
    return const [];
  }
}
