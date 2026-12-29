import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Reads [config] into the settings screen. Zero grace and block lengths use
/// the same defaults the watcher uses. A zero day start is midnight.
CalendarSettings settingsFromCalendar(CalendarConfig config) {
  final apps = <String, Set<String>>{};
  for (final name in calendarActivityBuckets) {
    final id = name.toLowerCase();
    final packages = <String>{};
    for (final bucket in config.buckets) {
      if (bucket.id != id && bucket.label != name) continue;
      packages.addAll(bucket.packageIds.where((id) => id.isNotEmpty));
    }
    apps[name] = packages;
  }
  return CalendarSettings(
    actualsCalendarId: config.actualsCalendarId,
    planCalendarId: config.planCalendarId,
    dayStartMinute: config.dayStartMinute,
    firstUnlock: config.useFirstUnlock,
    graceMinutes: config.graceMinutes <= 0 ? 30 : config.graceMinutes,
    minBlockMinutes: config.minBlockMinutes <= 0 ? 15 : config.minBlockMinutes,
    bucketApps: apps,
  );
}

/// Writes the screen onto [previous] without dropping place ids or the merge gap.
/// Scattered logging stays on. This screen has no switch for it.
CalendarConfig calendarConfigFromSettings(
  CalendarSettings settings,
  CalendarConfig previous,
) {
  final merge = previous.mergeGapMinutes <= 0 ? 5 : previous.mergeGapMinutes;
  final label = previous.scatteredLabel.isEmpty
      ? 'Scattered'
      : previous.scatteredLabel;
  final config = CalendarConfig(
    actualsCalendarId: settings.actualsCalendarId,
    planCalendarId: settings.planCalendarId,
    dayStartMinute: settings.dayStartMinute,
    useFirstUnlock: settings.firstUnlock,
    graceMinutes: settings.graceMinutes <= 0 ? 30 : settings.graceMinutes,
    minBlockMinutes: settings.minBlockMinutes <= 0
        ? 15
        : settings.minBlockMinutes,
    mergeGapMinutes: merge,
    logScatteredPhone: true,
    scatteredLabel: label,
  );
  for (final name in calendarActivityBuckets) {
    final id = name.toLowerCase();
    final places = <String>{};
    for (final bucket in previous.buckets) {
      if (bucket.id != id && bucket.label != name) continue;
      places.addAll(bucket.placeIds.where((place) => place.isNotEmpty));
    }
    final apps = settings.appsIn(name);
    if (apps.isEmpty && places.isEmpty) continue;
    config.buckets.add(
      ActivityBucket(
        id: id,
        label: name,
        packageIds: apps,
        placeIds: places,
        autoLog: true,
      ),
    );
  }
  return config;
}
