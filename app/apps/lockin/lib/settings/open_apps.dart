import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:lockin_ui/lockin_ui.dart';

// Symlink to catalog/bundle/settings.json.
const curatedOpenAsset = 'assets/bundle/settings.json';

const hiddenOpenPackages = <String>{
  'com.android.systemui',
  'com.android.permissioncontroller',
  'com.google.android.permissioncontroller',
  'com.google.android.gms',
  'com.android.packageinstaller',
  'com.google.android.packageinstaller',
};

const lockInPackages = <String>{
  'chrisalexanderpop.lockin.app',
  'dev.lockin.app',
  'dev.lockin.lockin',
  'dev.lockin.v2',
  'lockin',
};

class OpenAppGroup {
  const OpenAppGroup({
    required this.requiredApps,
    required this.defaults,
    required this.added,
  });

  final List<AlwaysOpenApp> requiredApps;
  final List<AlwaysOpenApp> defaults;
  final List<AlwaysOpenApp> added;
}

OpenAppGroup groupOpenApps({
  required List<String> pinned,
  required List<String> userOpen,
  required List<String> dismissed,
  required Map<String, String> installed,
  required List<String> curated,
  Map<String, Uint8List?> icons = const {},
}) {
  String labelFor(String id) {
    if (lockInPackages.contains(id)) return 'Lock-In';
    final named = installed[id];
    if (named != null && named.isNotEmpty) return named;
    return id;
  }

  AlwaysOpenApp row(
    String id, {
    String? subtitle,
    bool locked = false,
    bool off = false,
  }) {
    return AlwaysOpenApp(
      packageName: id,
      label: labelFor(id),
      subtitle: subtitle,
      image: icons[id],
      locked: locked,
      off: off,
    );
  }

  bool onThisPhone(String id) =>
      installed.containsKey(id) || lockInPackages.contains(id);

  final curatedSet = curated.toSet();
  final added = [
    for (final id in userOpen)
      if (id.isNotEmpty &&
          !curatedSet.contains(id) &&
          !hiddenOpenPackages.contains(id) &&
          !lockInPackages.contains(id))
        row(id),
  ];
  final defaults = [
    for (final id in curated)
      if (installed.containsKey(id)) row(id, off: dismissed.contains(id)),
  ];
  final skip = {
    ...hiddenOpenPackages,
    ...curatedSet,
    for (final app in added) app.packageName,
  };
  final requiredApps = [
    for (final id in pinned)
      if (id.isNotEmpty && !skip.contains(id) && onThisPhone(id))
        row(id, locked: true),
  ];
  final lockIns = requiredApps.where(
    (app) => lockInPackages.contains(app.packageName),
  );
  if (lockIns.length > 1) {
    return OpenAppGroup(
      requiredApps: [
        for (final app in requiredApps)
          lockInPackages.contains(app.packageName)
              ? row(app.packageName, subtitle: app.packageName, locked: true)
              : app,
      ],
      defaults: defaults,
      added: added,
    );
  }
  return OpenAppGroup(
    requiredApps: requiredApps,
    defaults: defaults,
    added: added,
  );
}

bool curatedOpenPackage(String packageName, List<String> curated) =>
    curated.contains(packageName);

List<String> curatedOpenAppIdsFromJson(String text) {
  final decoded = jsonDecode(text);
  if (decoded is! Map) return const [];
  final ids = decoded['curatedOpenAppIds'];
  if (ids is! List) return const [];
  return [
    for (final id in ids)
      if (id is String && id.isNotEmpty) id,
  ];
}

Future<List<String>> loadCuratedOpenAppIds() async {
  for (final path in const [
    '../../../catalog/bundle/settings.json',
    'catalog/bundle/settings.json',
  ]) {
    final file = File(path);
    if (!file.existsSync()) continue;
    return curatedOpenAppIdsFromJson(file.readAsStringSync());
  }
  return curatedOpenAppIdsFromJson(
    await rootBundle.loadString(curatedOpenAsset),
  );
}
