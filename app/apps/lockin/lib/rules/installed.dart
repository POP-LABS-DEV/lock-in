import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/device_repo.dart';
import 'decode.dart';
import 'save_flow.dart';

RuleTarget installedTarget(InstalledApp app) {
  return RuleTarget(
    name: app.label.isEmpty ? app.packageName : app.label,
    package: app.packageName,
    detail: app.packageName,
    icon: iconForPackage(app.packageName),
    image: app.icon.isEmpty ? null : Uint8List.fromList(app.icon),
  );
}

/// Launcher icons by package. A device that cannot list apps gives an empty map.
Future<Map<String, Uint8List>> installedIcons(DeviceRepo repo) async {
  try {
    final apps = decodeApps(await repo.installedApps());
    return {
      for (final app in apps.apps)
        if (app.icon.isNotEmpty) app.packageName: Uint8List.fromList(app.icon),
    };
  } catch (_) {
    return const {};
  }
}

List<RuleTarget> withIcons(
  List<RuleTarget> targets,
  Map<String, Uint8List> icons,
) {
  return [
    for (final target in targets)
      target.image == null && icons.containsKey(target.package)
          ? target.withImage(icons[target.package])
          : target,
  ];
}
