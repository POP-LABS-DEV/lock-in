import 'package:lockin_proto/lockin_proto.dart';

import 'rule_target.dart';

/// SMS apps. Android files these under social, and a text thread is not a feed.
const smsPackages = <String>{
  'com.google.android.apps.messaging',
  'com.samsung.android.messaging',
  'com.android.mms',
};

/// Contacts / Phone. Android files the address book under social too.
const addressBookPackages = <String>{
  'com.google.android.contacts',
  'com.android.contacts',
  'com.google.android.dialer',
  'com.android.dialer',
};

/// Chat apps Android also files under social. They belong on Messaging.
const chatPackages = <String>{
  'com.discord',
  'com.whatsapp',
  'com.whatsapp.w4b',
  'org.telegram.messenger',
  'org.thoughtcrime.securesms',
  'com.facebook.orca',
  'com.Slack',
  'com.viber.voip',
  'jp.naver.line.android',
  'com.microsoft.teams',
  'us.zoom.videomeetings',
  'com.google.android.apps.dynamite',
};

bool skipsSocialAuto(String package) =>
    smsPackages.contains(package) ||
    addressBookPackages.contains(package) ||
    chatPackages.contains(package);

/// Category that pulls [package] onto [list], when auto-match is on and it is
/// not excluded. Social Media never auto-claims SMS or chat.
String? matchedCategory(
  AppListDefinition list,
  String package,
  List<String> categories,
) {
  if (!list.autoMatchEnabled || list.excludedAppIds.contains(package)) {
    return null;
  }
  if (list.id == 'social' && skipsSocialAuto(package)) return null;
  for (final category in list.autoCategoryIds) {
    if (categories.contains(category)) return category;
  }
  return null;
}

/// Installed apps in [categoryId], skipping exclusions and the social-chat guard.
int appsInCategory(
  AppListDefinition list,
  String categoryId,
  List<RuleTarget> installed,
  Map<String, List<String>> categories,
) {
  var count = 0;
  for (final app in installed) {
    final labels = categories[app.id] ?? const <String>[];
    if (!labels.contains(categoryId)) continue;
    if (list.excludedAppIds.contains(app.id)) continue;
    if (list.id == 'social' && skipsSocialAuto(app.id)) continue;
    count++;
  }
  return count;
}

/// One package as the editor shows it: named, auto-matched, or excluded.
class ListSpot {
  const ListSpot({
    required this.target,
    required this.explicit,
    required this.excluded,
    this.autoCategory,
  });

  final RuleTarget target;
  final bool explicit;
  final bool excluded;
  final String? autoCategory;

  bool get matched => !excluded && (explicit || autoCategory != null);
}

List<ListSpot> spotsFor(
  AppListDefinition list,
  List<RuleTarget> installed,
  Map<String, List<String>> categories,
) {
  final known = {for (final app in installed) app.id: app};
  final spots = <ListSpot>[];
  final seen = <String>{};

  void add(String id) {
    if (id.isEmpty || !seen.add(id)) return;
    final labels = categories[id] ?? const <String>[];
    final lower = id.toLowerCase();
    final excluded =
        list.excludedAppIds.contains(id) ||
        list.excludedLinuxAppIds.any((have) => have.toLowerCase() == lower);
    final explicit = _namedOnList(list, id);
    final auto = matchedCategory(list, id, labels);
    if (!excluded && !explicit && auto == null) return;
    spots.add(
      ListSpot(
        target: known[id] ?? RuleTarget(name: id, package: id, detail: id),
        explicit: explicit,
        excluded: excluded,
        autoCategory: auto,
      ),
    );
  }

  for (final id in list.excludedAppIds) {
    add(id);
  }
  for (final id in list.appIds) {
    add(id);
  }
  for (final id in list.linuxAppIds) {
    add(id);
  }
  for (final id in list.excludedLinuxAppIds) {
    add(id);
  }
  for (final app in installed) {
    add(app.id);
  }
  return spots;
}

bool _namedOnList(AppListDefinition list, String id) {
  if (list.appIds.contains(id)) return true;
  final lower = id.toLowerCase();
  return list.linuxAppIds.any((have) => have.toLowerCase() == lower);
}

int matchedCount(
  AppListDefinition list,
  List<RuleTarget> installed,
  Map<String, List<String>> categories,
) {
  var count = 0;
  for (final spot in spotsFor(list, installed, categories)) {
    if (spot.matched) count++;
  }
  return count;
}
