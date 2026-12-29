import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _shortDays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
const _fullDays = [
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
  'Sunday',
];
const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// Phone surfaces that stay resumed while a real app is in front.
const _hiddenUsageApps = <String>{
  'com.android.systemui',
  'com.google.android.apps.nexuslauncher',
  'com.android.launcher',
  'com.android.launcher3',
};

const _categoryLabels = <String, String>{
  'social': 'Social',
  'video': 'Video',
  'shortform': 'Short Video',
  'messaging': 'Messaging',
  'games': 'Games',
  'gaming': 'Games',
  'news': 'News',
  'shopping': 'Shopping',
  'browser': 'Browsers',
  'browsers': 'Browsers',
  'audio': 'Audio',
  'music': 'Audio',
  'productivity': 'Productivity',
  'tools': 'Tools',
  'dating': 'Dating',
  'gambling': 'Gambling',
  'adult': 'Adult',
  'entertainment': 'Entertainment',
};

/// Folds on-device `ActivityLog`, policy bundle, installed app metadata/icons,
/// and app categories into the rich [ReviewWeek] dashboard model.
ReviewWeek buildReviewWeek({
  required ActivityLog log,
  required LockinSettings settings,
  required bool usageAccess,
  PolicyBundle? bundle,
  Map<String, Uint8List> icons = const {},
  Map<String, String> labels = const {},
  Map<String, List<String>> categories = const {},
  List<SyncedDayUsage> otherUsage = const [],
  String selfDeviceId = '',
  DateTime? now,
  int? tzOffsetMinutes,
}) {
  final clock = now ?? DateTime.now();
  final offset = tzOffsetMinutes ?? clock.timeZoneOffset.inMinutes;
  final dayStarts = settings.dayStartsMinute;
  final psychology = settings.psychology;
  final review = log.hasReview() ? log.review : Review();
  final insights = log.hasInsights() ? log.insights : Insights();

  final todayEpoch = _epochDay(clock.millisecondsSinceEpoch, offset, dayStarts);
  final windowStart = todayEpoch - 6;

  final activeBundle = bundle ?? PolicyBundle();
  final appLists = mergeAppLists(activeBundle);
  final ruledApps = _ruledPackages(activeBundle);
  final flowTargets = _flowPrimaryApps(activeBundle);
  final nightWindows = _nightWindows(activeBundle);

  // Index rollups by epoch day for fast lookup.
  final rollupByDay = <int, DailyRollup>{
    for (final r in insights.days) r.epochDay.toInt(): r,
  };

  // Accumulate per-day hourly buckets, app stats, prior 7-day total, and sites
  // directly from the retained 14-day UsageSample list.
  final dayHourly = List<List<int>>.generate(7, (_) => List<int>.filled(24, 0));
  final weekHourlyFromSamples = List<int>.filled(24, 0);
  final appDailyMs = <String, List<int>>{};
  final appHourlyMs = <String, List<int>>{};
  final appSampleOpens = <String, List<int>>{};
  final siteTotals = <String, ({int ms, int opens})>{};
  final daySiteTotals = List.generate(
    7,
    (_) => <String, ({int ms, int opens})>{},
  );
  var previousWeekMs = 0;

  for (final sample in log.samples) {
    final start = sample.startUnixMs.toInt();
    final fg = sample.foregroundMs.toInt();
    final opens = sample.opens;
    final appId = sample.appId;
    final host = sample.host.trim().toLowerCase();
    if (start <= 0 || (fg <= 0 && opens <= 0)) continue;
    if (_isHiddenUsageApp(appId)) continue;

    final startDay = _epochDay(start, offset, dayStarts);
    final inWeek = startDay >= windowStart && startDay < windowStart + 7;
    final inPrevWeek = startDay >= windowStart - 7 && startDay < windowStart;

    // A host row breaks down browser time the focus sample already counted.
    if (host.isNotEmpty) {
      if (inWeek) {
        final slot = startDay - windowStart;
        final prev = siteTotals[host] ?? (ms: 0, opens: 0);
        siteTotals[host] = (
          ms: prev.ms + math.max(0, fg),
          opens: prev.opens + math.max(0, opens),
        );
        final dayMap = daySiteTotals[slot];
        final dayPrev = dayMap[host] ?? (ms: 0, opens: 0);
        dayMap[host] = (
          ms: dayPrev.ms + math.max(0, fg),
          opens: dayPrev.opens + math.max(0, opens),
        );
      }
      continue;
    }

    if (inPrevWeek && fg > 0) {
      previousWeekMs += fg;
    }

    if (inWeek && opens > 0 && appId.isNotEmpty) {
      final slot = startDay - windowStart;
      (appSampleOpens[appId] ??= List<int>.filled(7, 0))[slot] += opens;
    }

    if (fg <= 0) continue;
    final end = start + fg;
    var cursor = start;
    var guard = 0;
    while (cursor < end && guard < 256) {
      final day = _epochDay(cursor, offset, dayStarts);
      final dayEnd = _usageDayStartUnixMs(day + 1, offset, dayStarts);
      final hourEnd = _nextHourStartUnixMs(cursor, offset);
      var slice = math.min(end, math.min(dayEnd, hourEnd));
      if (slice <= cursor) slice = math.min(end, cursor + 1);
      final span = slice - cursor;
      if (day >= windowStart && day < windowStart + 7) {
        final idx = day - windowStart;
        final hour = _localHour(cursor, offset);
        dayHourly[idx][hour] += span;
        weekHourlyFromSamples[hour] += span;
        if (appId.isNotEmpty) {
          (appDailyMs[appId] ??= List<int>.filled(7, 0))[idx] += span;
          (appHourlyMs[appId] ??= List<int>.filled(24, 0))[hour] += span;
        }
      }
      cursor = slice;
      guard++;
    }
  }

  // Fallback prior 7-day total from DailyRollup if raw samples were pruned.
  if (previousWeekMs == 0) {
    for (var d = windowStart - 7; d < windowStart; d++) {
      previousWeekMs += _visibleRollupMs(rollupByDay[d]);
    }
  }

  // Fold block records for per-day, per-hour, and per-app block counts.
  final weekBlockHours = List<int>.filled(24, 0);
  final dayBlockHours = List<List<int>>.generate(
    7,
    (_) => List<int>.filled(24, 0),
  );
  final appWeekBlocks = <String, int>{};
  final appDayBlocks = List<Map<String, int>>.generate(7, (_) => {});

  for (final block in log.blocks) {
    if (block.decision != Decision.DECISION_BLOCK) continue;
    final at = block.atUnixMs.toInt();
    if (at <= 0) continue;
    final day = _epochDay(at, offset, dayStarts);
    if (day < windowStart || day >= windowStart + 7) continue;
    final idx = day - windowStart;
    final hour = _localHour(at, offset);
    weekBlockHours[hour]++;
    dayBlockHours[idx][hour]++;
    if (block.appId.isNotEmpty) {
      appWeekBlocks[block.appId] = (appWeekBlocks[block.appId] ?? 0) + 1;
      appDayBlocks[idx][block.appId] =
          (appDayBlocks[idx][block.appId] ?? 0) + 1;
    }
  }

  final remote = _remoteUsage(
    days: otherUsage,
    selfDeviceId: selfDeviceId,
    windowStart: windowStart,
    offset: offset,
    dayStarts: dayStarts,
    appHourlyMs: appHourlyMs,
  );

  // Build 7 daily entries for the rolling last 7 days ending today.
  final weekAppTotals = <String, _AppAgg>{};
  final daily = <ReviewDay>[];

  for (var i = 0; i < 7; i++) {
    final epoch = windowStart + i;
    final weekdayIdx = _weekdayIndex(epoch);
    final rollup = rollupByDay[epoch];
    final dayAppsMap = <String, _AppAgg>{};

    if (rollup != null) {
      for (final app in rollup.topApps) {
        if (app.appId.isEmpty && app.displayName.isEmpty) continue;
        final id = app.appId.isNotEmpty ? app.appId : app.displayName;
        if (_isHiddenUsageApp(id)) continue;
        final name = _resolveName(id, app.displayName, labels);
        dayAppsMap[id] = _AppAgg(
          appId: id,
          name: name,
          foregroundMs: app.foregroundMs.toInt(),
          opens: app.opens,
        );
      }
    }

    // Merge any app present in raw samples for this day.
    for (final entry in appDailyMs.entries) {
      final ms = entry.value[i];
      final opens = appSampleOpens[entry.key]?[i] ?? 0;
      if (ms <= 0 && opens <= 0) continue;
      final existing = dayAppsMap[entry.key];
      if (existing == null) {
        dayAppsMap[entry.key] = _AppAgg(
          appId: entry.key,
          name: _resolveName(entry.key, '', labels),
          foregroundMs: ms,
          opens: opens,
        );
      } else {
        existing.foregroundMs = math.max(existing.foregroundMs, ms);
        existing.opens = math.max(existing.opens, opens);
      }
    }

    final remoteApps = remote.apps[epoch];
    var remoteDayMs = 0;
    if (remoteApps != null) {
      for (final entry in remoteApps.entries) {
        remoteDayMs += entry.value.ms;
        final existing = dayAppsMap[entry.key];
        if (existing == null) {
          dayAppsMap[entry.key] = _AppAgg(
            appId: entry.key,
            name: _resolveName(entry.key, '', labels),
            foregroundMs: entry.value.ms,
            opens: entry.value.opens,
          );
        } else {
          existing.foregroundMs += entry.value.ms;
          existing.opens += entry.value.opens;
        }
        final daily = appDailyMs[entry.key];
        if (daily != null) daily[i] += entry.value.ms;
      }
    }

    final dayAppsList = dayAppsMap.values.toList()
      ..sort((a, b) => b.foregroundMs.compareTo(a.foregroundMs));

    for (final agg in dayAppsList) {
      final wk = weekAppTotals.putIfAbsent(
        agg.appId,
        () => _AppAgg(appId: agg.appId, name: agg.name),
      );
      wk.foregroundMs += agg.foregroundMs;
      wk.opens += agg.opens;
      wk.dailyMs[i] += agg.foregroundMs;
    }

    final sampleDayMs = dayHourly[i].fold<int>(0, (s, ms) => s + ms);
    for (var hour = 0; hour < 24; hour++) {
      final extra = remote.hourly[i][hour];
      if (extra <= 0) continue;
      dayHourly[i][hour] += extra;
      weekHourlyFromSamples[hour] += extra;
    }
    final rollupMs = _visibleRollupMs(rollup);
    final dayFg = math.max(rollupMs, sampleDayMs) + remoteDayMs;
    final blockCount = math.max(
      rollup?.blocks ?? 0,
      dayBlockHours[i].fold<int>(0, (s, b) => s + b),
    );

    daily.add(
      ReviewDay(
        epochDay: epoch,
        shortLabel: _shortDays[weekdayIdx],
        fullLabel: _fullDays[weekdayIdx],
        foregroundMs: dayFg,
        lateNightMs: rollup?.lateNightMs.toInt() ?? 0,
        blocks: blockCount,
        grants: rollup?.grants ?? 0,
        tamper: rollup?.tamper ?? 0,
        isToday: epoch == todayEpoch,
        hourlyMs: dayHourly[i],
        blockHours: dayBlockHours[i],
        sites: sitesFromTotals(daySiteTotals[i]),
        apps: [
          for (final agg in dayAppsList)
            _toEntry(
              agg: agg,
              blocks: appDayBlocks[i][agg.appId] ?? 0,
              category: _resolveCategory(agg.appId, appLists, categories),
              icons: icons,
              hasRule: ruledApps.contains(agg.appId),
              dailyMs: appDailyMs[agg.appId] ?? agg.dailyMs,
              hourlyMs: appHourlyMs[agg.appId] ?? const [],
            ),
        ],
      ),
    );
  }

  final rankedApps = weekAppTotals.values.toList()
    ..sort((a, b) => b.foregroundMs.compareTo(a.foregroundMs));
  final apps = [
    for (final agg in rankedApps)
      _toEntry(
        agg: agg,
        blocks: appWeekBlocks[agg.appId] ?? 0,
        category: _resolveCategory(agg.appId, appLists, categories),
        icons: icons,
        hasRule: ruledApps.contains(agg.appId),
        dailyMs: appDailyMs[agg.appId] ?? agg.dailyMs,
        hourlyMs: appHourlyMs[agg.appId] ?? const [],
      ),
  ];

  // Category share rollup across week apps.
  final catTotals = <String, int>{};
  for (final app in apps) {
    if (app.foregroundMs <= 0) continue;
    final label = app.category ?? 'Other';
    catTotals[label] = (catTotals[label] ?? 0) + app.foregroundMs;
  }
  final sortedCats = catTotals.entries.toList()
    ..sort((a, b) => b.value.compareTo(a.value));
  final categoryShares = _foldCategoryShares(sortedCats);

  // Websites folded from browser samples.
  final sites = sitesFromTotals(siteTotals);

  // Prefer week-scoped hourly totals from samples when available, else insights.
  final hasSampleHours = weekHourlyFromSamples.any((ms) => ms > 0);
  final hours = hasSampleHours
      ? weekHourlyFromSamples
      : [for (final ms in insights.hourlyMs) ms.toInt()];

  final fires = [
    for (final fire in review.fires)
      () {
        final appId = flowTargets[fire.flowId];
        return FireEntry(
          title: fire.title.isEmpty ? fire.flowId : fire.title,
          blocks: fire.blocks,
          frictions: fire.frictions,
          appId: appId,
          icon: appId == null
              ? Icons.shield_outlined
              : TargetIcon.iconFor(appId),
          image: appId == null ? null : icons[appId],
        );
      }(),
  ];

  final grants = [
    for (final reason in review.grantReasons)
      () {
        final at = reason.atUnixMs.toInt();
        final day = at > 0 ? _epochDay(at, offset, dayStarts) : -1;
        final dayIdx = (day >= windowStart && day < windowStart + 7)
            ? day - windowStart
            : null;
        return GrantEntry(
          reason: reason.reason,
          when: _whenLabel(at),
          dayIndex: dayIdx,
        );
      }(),
  ];

  final suggestions = [
    for (final suggestion in insights.suggestions)
      () {
        final appId = _suggestionAppId(suggestion);
        return SuggestionEntry(
          id: suggestion.id,
          title: suggestion.title,
          detail: suggestion.detail,
          appId: appId,
          icon: appId == null ? Icons.apps_outlined : TargetIcon.iconFor(appId),
          image: appId == null ? null : icons[appId],
        );
      }(),
  ];

  return ReviewWeek(
    usageAccess: usageAccess,
    weeklyReview: psychology.weeklyReview,
    reviewDay: psychology.reviewDay.value,
    reviewMinute: psychology.reviewMinute,
    weekLabel: _weekRangeLabel(windowStart),
    previousWeekMs: previousWeekMs,
    nightWindows: nightWindows,
    daily: daily,
    hours: hours,
    blockHours: weekBlockHours,
    apps: apps,
    categories: categoryShares,
    sites: sites.take(8).toList(),
    fires: fires,
    grants: grants,
    why: review.whyAnswers.toList(),
    suggestions: suggestions,
    reflection: review.reflection,
  );
}

List<SiteUsageEntry> sitesFromTotals(
  Map<String, ({int ms, int opens})> totals,
) {
  final sites = [
    for (final entry in totals.entries)
      if (entry.value.ms > 0)
        SiteUsageEntry(
          host: entry.key,
          foregroundMs: entry.value.ms,
          opens: entry.value.opens,
        ),
  ]..sort((a, b) => b.foregroundMs.compareTo(a.foregroundMs));
  return sites.take(8).toList();
}

/// Builds the compact [UsageSnapshotData] displayed on `RulesHomeScreen`.
UsageSnapshotData buildUsageSnapshot({
  required ActivityLog log,
  required LockinSettings settings,
  required bool usageAccess,
  Map<String, Uint8List> icons = const {},
  Map<String, String> labels = const {},
  List<SyncedDayUsage> otherUsage = const [],
  String selfDeviceId = '',
  DateTime? now,
  int? tzOffsetMinutes,
  String usageOffLabel = 'Enable usage access',
}) {
  final clock = now ?? DateTime.now();
  final offset = tzOffsetMinutes ?? clock.timeZoneOffset.inMinutes;
  final dayStarts = settings.dayStartsMinute;
  final todayEpoch = _epochDay(clock.millisecondsSinceEpoch, offset, dayStarts);
  final insights = log.hasInsights() ? log.insights : Insights();
  final rollupByDay = <int, DailyRollup>{
    for (final r in insights.days) r.epochDay.toInt(): r,
  };

  final remoteToday = _remoteAppTotals(
    days: otherUsage,
    selfDeviceId: selfDeviceId,
    epoch: todayEpoch,
  );

  final series = <double>[];
  var weekMs = 0;
  for (var i = 6; i >= 0; i--) {
    final day = todayEpoch - i;
    var ms = _visibleRollupMs(rollupByDay[day]);
    if (day == todayEpoch) ms += remoteToday.ms;
    series.add(ms / 60000.0);
    weekMs += ms;
  }

  final todayRollup = rollupByDay[todayEpoch];
  final todayMs = _visibleRollupMs(todayRollup) + remoteToday.ms;
  final blocksToday = todayRollup?.blocks ?? 0;

  // Prefer today's top apps, falling back to latest active day's top apps.
  List<AppUsage> topSource = todayRollup?.topApps ?? const [];
  var topEpoch = todayEpoch;
  if (topSource.where((app) => !_isHiddenUsageApp(_appUsageId(app))).isEmpty &&
      remoteToday.apps.isEmpty) {
    for (var i = 1; i <= 6; i++) {
      final candidate = rollupByDay[todayEpoch - i]?.topApps;
      if (candidate != null &&
          candidate.any((app) => !_isHiddenUsageApp(_appUsageId(app)))) {
        topSource = candidate;
        topEpoch = todayEpoch - i;
        break;
      }
    }
  }

  final ranked = <String, _SnapRank>{};
  for (final app in topSource) {
    final id = _appUsageId(app);
    if (id.isEmpty || _isHiddenUsageApp(id)) continue;
    ranked[id] = _SnapRank(
      name: _resolveName(id, app.displayName, labels),
      ms: app.foregroundMs.toInt(),
    );
  }
  if (topEpoch == todayEpoch) {
    for (final entry in remoteToday.apps.entries) {
      final existing = ranked[entry.key];
      ranked[entry.key] = _SnapRank(
        name: existing?.name ?? _resolveName(entry.key, '', labels),
        ms: (existing?.ms ?? 0) + entry.value.ms,
      );
    }
  }
  final rankedApps = ranked.entries.toList()
    ..sort((a, b) => b.value.ms.compareTo(a.value.ms));
  final topApps = [
    for (final app in rankedApps.take(3))
      UsageSnapshotApp(
        name: app.value.name,
        icon: TargetIcon.iconFor(app.key),
        image: icons[app.key],
      ),
  ];

  return UsageSnapshotData(
    todayMs: todayMs,
    weekMs: weekMs,
    blocksToday: blocksToday,
    dailySeries: series,
    topApps: topApps,
    usageAccess: usageAccess,
    usageOffLabel: usageOffLabel,
  );
}

class _AppAgg {
  _AppAgg({
    required this.appId,
    required this.name,
    this.foregroundMs = 0,
    this.opens = 0,
  });

  final String appId;
  final String name;
  int foregroundMs;
  int opens;
  final List<int> dailyMs = List<int>.filled(7, 0);
}

AppUsageEntry _toEntry({
  required _AppAgg agg,
  required int blocks,
  required String? category,
  required Map<String, Uint8List> icons,
  required bool hasRule,
  required List<int> dailyMs,
  required List<int> hourlyMs,
}) {
  return AppUsageEntry(
    appId: agg.appId,
    name: agg.name,
    foregroundMs: agg.foregroundMs,
    opens: agg.opens,
    blocks: blocks,
    category: category,
    icon: TargetIcon.iconFor(agg.appId),
    image: icons[agg.appId],
    dailyMs: List<int>.unmodifiable(dailyMs),
    hourlyMs: List<int>.unmodifiable(hourlyMs),
    hasRule: hasRule,
  );
}

List<CategoryShare> _foldCategoryShares(List<MapEntry<String, int>> sorted) {
  if (sorted.length <= 1) return const [];
  if (sorted.length <= 5) {
    return [
      for (final e in sorted)
        CategoryShare(
          id: e.key.toLowerCase(),
          label: e.key,
          foregroundMs: e.value,
        ),
    ];
  }
  final top = sorted.take(4).toList();
  final restMs = sorted.skip(4).fold<int>(0, (sum, e) => sum + e.value);
  return [
    for (final e in top)
      CategoryShare(
        id: e.key.toLowerCase(),
        label: e.key,
        foregroundMs: e.value,
      ),
    if (restMs > 0)
      CategoryShare(id: 'other', label: 'Other', foregroundMs: restMs),
  ];
}

String _resolveName(
  String appId,
  String displayName,
  Map<String, String> labels,
) {
  final installed = labels[appId]?.trim();
  if (installed != null && installed.isNotEmpty) return installed;
  if (displayName.trim().isNotEmpty) return displayName.trim();
  return appId;
}

String? _resolveCategory(
  String appId,
  List<AppListDefinition> appLists,
  Map<String, List<String>> categories,
) {
  final rawCats = categories[appId] ?? const <String>[];
  for (final list in appLists) {
    if (list.excludedAppIds.contains(appId)) continue;
    final explicit = list.appIds.contains(appId);
    final auto = matchedCategory(list, appId, rawCats) != null;
    if ((explicit || auto) && list.title.trim().isNotEmpty) {
      return list.title.trim();
    }
  }
  for (final cat in rawCats) {
    final key = cat.trim().toLowerCase();
    if (key.isEmpty) continue;
    return _categoryLabels[key] ?? '${key[0].toUpperCase()}${key.substring(1)}';
  }
  return null;
}

Set<String> _ruledPackages(PolicyBundle bundle) {
  final ruled = <String>{};
  for (final flow in bundle.flows) {
    if (!flow.enabled) continue;
    for (final sel in flow.selects) {
      if (sel.kind == 'app' && sel.key.isNotEmpty) {
        ruled.add(sel.key);
      }
    }
  }
  return ruled;
}

Map<String, String> _flowPrimaryApps(PolicyBundle bundle) {
  final map = <String, String>{};
  for (final flow in bundle.flows) {
    for (final sel in flow.selects) {
      if (sel.kind == 'app' && sel.key.isNotEmpty) {
        map[flow.id] = sel.key;
        break;
      }
    }
  }
  return map;
}

List<(int, int)> _nightWindows(PolicyBundle bundle) {
  final windows = <(int, int)>[];
  for (final plan in bundle.nightPlans) {
    if (!plan.enabled) continue;
    if (plan.lightsOutMinute == plan.wakeMinute) continue;
    windows.add((plan.lightsOutMinute, plan.wakeMinute));
  }
  return windows;
}

String? _suggestionAppId(Suggestion suggestion) {
  if (suggestion.hasProposed()) {
    for (final sel in suggestion.proposed.selects) {
      if (sel.kind == 'app' && sel.key.isNotEmpty) return sel.key;
    }
  }
  if (suggestion.id.startsWith('suggest:')) {
    final id = suggestion.id.substring('suggest:'.length).trim();
    if (id.isNotEmpty) return id;
  }
  return null;
}

bool _isHiddenUsageApp(String appId) => _hiddenUsageApps.contains(appId);

String _appUsageId(AppUsage app) =>
    app.appId.isNotEmpty ? app.appId : app.displayName;

int _visibleRollupMs(DailyRollup? rollup) {
  if (rollup == null) return 0;
  var hidden = 0;
  for (final app in rollup.topApps) {
    if (_isHiddenUsageApp(_appUsageId(app))) hidden += app.foregroundMs.toInt();
  }
  return math.max(0, rollup.foregroundMs.toInt() - hidden);
}

class _RemoteUse {
  final Map<int, Map<String, ({int ms, int opens})>> apps = {};
  final List<List<int>> hourly = List<List<int>>.generate(
    7,
    (_) => List<int>.filled(24, 0),
  );
}

class _SnapRank {
  const _SnapRank({required this.name, required this.ms});

  final String name;
  final int ms;
}

class _RemoteApps {
  int ms = 0;
  final Map<String, ({int ms, int opens})> apps = {};
}

_RemoteApps _remoteAppTotals({
  required List<SyncedDayUsage> days,
  required String selfDeviceId,
  required int epoch,
}) {
  final out = _RemoteApps();
  if (selfDeviceId.isEmpty) return out;
  for (final day in days) {
    if (_epochFromUsageDay(day.usageDay) != epoch) continue;
    for (final contrib in day.byDevice.values) {
      if (contrib.deviceId.isEmpty || contrib.deviceId == selfDeviceId) {
        continue;
      }
      for (final counter in contrib.counters) {
        final added = _counterApp(counter);
        if (added == null) continue;
        out.ms += added.ms;
        final prev = out.apps[added.id];
        out.apps[added.id] = (
          ms: (prev?.ms ?? 0) + added.ms,
          opens: (prev?.opens ?? 0) + added.opens,
        );
      }
    }
  }
  return out;
}

_RemoteUse _remoteUsage({
  required List<SyncedDayUsage> days,
  required String selfDeviceId,
  required int windowStart,
  required int offset,
  required int dayStarts,
  required Map<String, List<int>> appHourlyMs,
}) {
  final remote = _RemoteUse();
  if (selfDeviceId.isEmpty) return remote;
  for (final day in days) {
    final epoch = _epochFromUsageDay(day.usageDay);
    final inWindow = epoch >= windowStart && epoch < windowStart + 7;
    for (final contrib in day.byDevice.values) {
      if (contrib.deviceId.isEmpty || contrib.deviceId == selfDeviceId) {
        continue;
      }
      for (final counter in contrib.counters) {
        final added = _counterApp(counter);
        if (added == null) continue;
        if (inWindow) {
          final apps = remote.apps.putIfAbsent(epoch, () => {});
          final prev = apps[added.id];
          apps[added.id] = (
            ms: (prev?.ms ?? 0) + added.ms,
            opens: (prev?.opens ?? 0) + added.opens,
          );
        }
        _addCounterHours(
          counter: counter,
          appId: added.id,
          updatedAtUnixMs: contrib.updatedAtUnixMs.toInt(),
          windowStart: windowStart,
          offset: offset,
          dayStarts: dayStarts,
          remote: remote,
          appHourlyMs: appHourlyMs,
        );
      }
    }
  }
  return remote;
}

({String id, int ms, int opens})? _counterApp(UsageCounter counter) {
  if (!counter.hasSelector()) return null;
  final sel = counter.selector;
  if (sel.kind != 'app' || sel.key.isEmpty || _isHiddenUsageApp(sel.key)) {
    return null;
  }
  final ms = math.max(0, counter.foregroundMsDay.toInt());
  final opens = math.max(0, counter.opensDay);
  if (ms <= 0 && opens <= 0) return null;
  return (id: sel.key, ms: ms, opens: opens);
}

void _addCounterHours({
  required UsageCounter counter,
  required String appId,
  required int updatedAtUnixMs,
  required int windowStart,
  required int offset,
  required int dayStarts,
  required _RemoteUse remote,
  required Map<String, List<int>> appHourlyMs,
}) {
  final buckets = counter.foregroundMsBuckets;
  if (buckets.isEmpty || updatedAtUnixMs <= 0) return;
  final newest = updatedAtUnixMs ~/ 300000;
  for (var i = 0; i < buckets.length; i++) {
    final ms = buckets[i].toInt();
    if (ms <= 0) continue;
    final start = (newest - (buckets.length - 1 - i)) * 300000;
    final day = _epochDay(start, offset, dayStarts);
    if (day < windowStart || day >= windowStart + 7) continue;
    final hour = _localHour(start, offset);
    remote.hourly[day - windowStart][hour] += ms;
    (appHourlyMs[appId] ??= List<int>.filled(24, 0))[hour] += ms;
  }
}

/// `YYYY-MM-DD` usage-day key to the same epoch day the review uses.
int _epochFromUsageDay(String day) {
  final parts = day.split('-');
  if (parts.length != 3) return -1;
  final year = int.tryParse(parts[0]);
  final month = int.tryParse(parts[1]);
  final date = int.tryParse(parts[2]);
  if (year == null || month == null || date == null) return -1;
  if (month < 1 || month > 12 || date < 1 || date > 31) return -1;
  return DateTime.utc(year, month, date).millisecondsSinceEpoch ~/ 86400000;
}

int _epochDay(int atUnixMs, int offsetMinutes, int dayStartsMinute) {
  if (atUnixMs <= 0) return 0;
  final localMinutes = (atUnixMs ~/ 60000) + offsetMinutes - dayStartsMinute;
  return _floorDiv(localMinutes, 1440);
}

int _usageDayStartUnixMs(int epochDay, int offsetMinutes, int dayStartsMinute) {
  final localMinutes = epochDay * 1440 + dayStartsMinute;
  return (localMinutes - offsetMinutes) * 60000;
}

int _nextHourStartUnixMs(int atUnixMs, int offsetMinutes) {
  final localMs = atUnixMs + offsetMinutes * 60000;
  final hourIndex = _floorDiv(localMs, 3600000);
  return (hourIndex + 1) * 3600000 - offsetMinutes * 60000;
}

int _localHour(int atUnixMs, int offsetMinutes) {
  final localMs = atUnixMs + offsetMinutes * 60000;
  final hourIndex = _floorDiv(localMs, 3600000);
  final mod = hourIndex % 24;
  return mod < 0 ? mod + 24 : mod;
}

int _weekdayIndex(int epochDay) {
  final mod = (epochDay + 3) % 7;
  return mod < 0 ? mod + 7 : mod; // 0 = Monday..6 = Sunday
}

int _floorDiv(int a, int b) {
  var q = a ~/ b;
  if ((a ^ b) < 0 && a % b != 0) q -= 1;
  return q;
}

String _weekRangeLabel(int startEpochDay) {
  final start = DateTime.utc(1970, 1, 1).add(Duration(days: startEpochDay));
  final end = start.add(const Duration(days: 6));
  final startMonth = _months[start.month - 1];
  final endMonth = _months[end.month - 1];
  if (start.month == end.month) {
    return '$startMonth ${start.day} – ${end.day}';
  }
  return '$startMonth ${start.day} – $endMonth ${end.day}';
}

String _whenLabel(int atUnixMs) {
  if (atUnixMs <= 0) return '';
  final local = DateTime.fromMillisecondsSinceEpoch(atUnixMs);
  return '${_shortDays[local.weekday - 1]} ${minuteLabel(local.hour * 60 + local.minute)}';
}
