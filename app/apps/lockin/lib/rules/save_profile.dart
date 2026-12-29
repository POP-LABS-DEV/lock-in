import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'days.dart';

DeviceScope deviceScopeFromCode(String code, {DeviceScope? base}) {
  return switch (code) {
    'android' => DeviceScope(
      platforms: PlatformList(platforms: [Platform.PLATFORM_ANDROID]),
    ),
    'linux' => DeviceScope(
      platforms: PlatformList(platforms: [Platform.PLATFORM_LINUX]),
    ),
    _ =>
      base != null && base.hasOnly()
          ? base.deepCopy()
          : DeviceScope(all: AllDevices()),
  };
}

String codeFromDeviceScope(DeviceScope? scope) {
  if (scope == null || !scope.hasPlatforms()) return 'all';
  final platforms = scope.platforms.platforms;
  if (platforms.length == 1) {
    if (platforms.first == Platform.PLATFORM_ANDROID) return 'android';
    if (platforms.first == Platform.PLATFORM_LINUX) return 'linux';
  }
  return 'all';
}

/// True when [window] spans each listed weekday as a full usage day.
/// Matches `lockin_policy::gate::is_all_day_window`, including legacy
/// `00:00..23:59` (`0..1439`) and `00:00..24:00` (`0..1440`) windows.
bool isAllDayWindow(WeeklyWindow window) =>
    window.allDay || (window.startMinute == 0 && window.endMinute >= 1439);

Profile profileFromDraft(ProfileDraft draft, {Profile? base}) {
  final profile = base?.deepCopy() ?? Profile();
  profile
    ..id = draft.id.isEmpty
        ? 'profile-${DateTime.now().microsecondsSinceEpoch}'
        : draft.id
    ..title = draft.name
    ..summary = ''
    ..enabled = draft.enabled
    ..hideFromAll = draft.hideFromAll
    ..deviceScope = deviceScopeFromCode(
      draft.deviceScope,
      base: base != null && base.hasDeviceScope() ? base.deviceScope : null,
    );
  if (profile.kind == ProfileKind.PROFILE_KIND_UNSPECIFIED) {
    profile.kind = ProfileKind.PROFILE_KIND_STANDARD;
  }
  profile.active.clear();
  if (draft.scheduled) {
    profile.active.add(
      draft.allDay
          ? WeeklyWindow(
              days: dayValues(draft.days),
              startMinute: 0,
              endMinute: 1440,
              allDay: true,
            )
          : WeeklyWindow(
              days: dayValues(draft.days),
              startMinute: draft.startMinute,
              endMinute: draft.endMinute,
              allDay: false,
            ),
    );
  }
  profile.disabledDates
    ..clear()
    ..addAll(calendarRangesFor(draft.disabledDates));
  return profile;
}

int _yyyymmdd(DateTime date) => date.year * 10000 + date.month * 100 + date.day;

DateTime? _dateFromYyyymmdd(int value) {
  if (value < 10101) return null;
  final year = value ~/ 10000;
  final month = (value ~/ 100) % 100;
  final day = value % 100;
  if (month < 1 || month > 12 || day < 1 || day > 31) return null;
  final date = DateTime(year, month, day);
  if (date.year != year || date.month != month || date.day != day) return null;
  return date;
}

/// Sorted, de-duplicated calendar ranges for [dates].
List<CalendarDateRange> calendarRangesFor(List<ProfileDateOff> dates) {
  final unique = <String, CalendarDateRange>{};
  for (final raw in dates) {
    final date = normalizeProfileDateOff(raw);
    final start = _yyyymmdd(date.start);
    final end = date.end == null ? start : _yyyymmdd(date.end!);
    unique['$start:$end'] = CalendarDateRange(
      startYyyymmdd: start,
      endYyyymmdd: end,
    );
  }
  final ranges = unique.values.toList()
    ..sort((a, b) {
      final byStart = a.startYyyymmdd.compareTo(b.startYyyymmdd);
      return byStart != 0 ? byStart : a.endYyyymmdd.compareTo(b.endYyyymmdd);
    });
  return ranges;
}

List<ProfileDateOff> profileDatesFrom(Iterable<CalendarDateRange> ranges) {
  var dates = const <ProfileDateOff>[];
  for (final range in ranges) {
    final start = _dateFromYyyymmdd(range.startYyyymmdd);
    if (start == null) continue;
    final endValue = range.endYyyymmdd;
    final end = endValue == 0 || endValue == range.startYyyymmdd
        ? null
        : _dateFromYyyymmdd(endValue);
    dates = withProfileDateOff(dates, ProfileDateOff(start: start, end: end));
  }
  return dates;
}

ProfileDraft profileDraftFrom(Profile profile, PolicyBundle bundle) {
  final window = profile.active.firstOrNull;
  final days = window == null ? const <int>{} : dayIndexes(window.days);
  final allDay = window != null && isAllDayWindow(window);
  final dayStartsMinute = bundle.hasSettings()
      ? bundle.settings.dayStartsMinute
      : 0;
  return ProfileDraft(
    id: profile.id,
    name: profile.title,
    enabled: profile.enabled,
    scheduled: window != null,
    allDay: allDay,
    dayStartsMinute: dayStartsMinute,
    days: days.isEmpty ? const {0, 1, 2, 3, 4} : days,
    startMinute: allDay ? 9 * 60 : (window?.startMinute ?? 9 * 60),
    endMinute: allDay ? 17 * 60 : (window?.endMinute ?? 17 * 60),
    hideFromAll: profile.hideFromAll,
    deviceScope: codeFromDeviceScope(
      profile.hasDeviceScope() ? profile.deviceScope : null,
    ),
    disabledDates: profileDatesFrom(profile.disabledDates),
    rules: [
      for (final flow in bundle.flows)
        if (flow.profileId == profile.id)
          flow.summary.isEmpty ? flow.title : flow.summary,
    ],
  );
}

String? profileRefusal(ProfileDraft draft) {
  if (draft.name.isEmpty) return 'This profile was not saved. Give it a name.';
  if (draft.scheduled && draft.days.isEmpty) {
    return 'This profile was not saved. Pick at least one day.';
  }
  if (draft.scheduled &&
      !draft.allDay &&
      draft.startMinute == draft.endMinute) {
    return 'This profile was not saved. It starts and ends at the same time.';
  }
  return null;
}
