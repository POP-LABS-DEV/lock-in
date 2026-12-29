import 'dart:typed_data';

import 'package:flutter/material.dart';

/// One week of on-device usage and enforcement telemetry, formatted for [ReviewScreen].
class ReviewWeek {
  const ReviewWeek({
    this.usageAccess = true,
    this.weeklyReview = false,
    this.reviewDay = 0,
    this.reviewMinute = 20 * 60,
    this.weekLabel = '',
    this.previousWeekMs = 0,
    this.nightWindows = const [],
    this.daily = const [],
    this.hours = const [],
    this.blockHours = const [],
    this.apps = const [],
    this.categories = const [],
    this.sites = const [],
    this.fires = const [],
    this.grants = const [],
    this.why = const [],
    this.suggestions = const [],
    this.reflection = '',
  });

  final bool usageAccess;
  final bool weeklyReview;

  /// 1 is Monday and 7 is Sunday. 0 means no scheduled day.
  final int reviewDay;
  final int reviewMinute;

  /// Human-readable date span, e.g. `Nov 23 – Nov 29`.
  final String weekLabel;

  /// Prior 7-day foreground total in milliseconds, for factual comparison.
  final int previousWeekMs;

  /// Active night-plan windows as `(startMinute, endMinute)` pairs in `0..1440`.
  final List<(int, int)> nightWindows;

  /// Up to 7 daily entries ordered Monday through Sunday.
  final List<ReviewDay> daily;

  /// Foreground milliseconds for local hours 0 through 23 across the week.
  final List<int> hours;

  /// Block counts for local hours 0 through 23 across the week.
  final List<int> blockHours;

  /// Week-aggregated ranked apps.
  final List<AppUsageEntry> apps;

  /// Categorized usage totals for the week.
  final List<CategoryShare> categories;

  /// Browser website usage folded from `UsageSample.host`.
  final List<SiteUsageEntry> sites;

  final List<FireEntry> fires;
  final List<GrantEntry> grants;
  final List<String> why;
  final List<SuggestionEntry> suggestions;
  final String reflection;

  int get totalForegroundMs {
    final fromDaily = daily.fold<int>(0, (sum, d) => sum + d.foregroundMs);
    if (fromDaily > 0) return fromDaily;
    final fromHours = hours.fold<int>(0, (sum, ms) => sum + ms);
    if (fromHours > 0) return fromHours;
    return apps.fold<int>(0, (sum, a) => sum + a.foregroundMs);
  }

  int get totalLateNightMs =>
      daily.fold<int>(0, (sum, d) => sum + d.lateNightMs);

  int get totalBlocks {
    final fromFires = fires.fold<int>(0, (sum, f) => sum + f.blocks);
    final fromDaily = daily.fold<int>(0, (sum, d) => sum + d.blocks);
    return fromFires >= fromDaily ? fromFires : fromDaily;
  }

  int get totalFrictions => fires.fold<int>(0, (sum, f) => sum + f.frictions);

  int get totalOpens {
    final fromApps = apps.fold<int>(0, (sum, a) => sum + a.opens);
    if (fromApps > 0) return fromApps;
    return daily.fold<int>(
      0,
      (sum, d) => sum + d.apps.fold<int>(0, (s, a) => s + a.opens),
    );
  }

  int get activeDaysCount => daily.where((d) => d.foregroundMs > 0).length;

  int get dailyAverageMs {
    final active = activeDaysCount;
    if (active <= 0) return 0;
    return totalForegroundMs ~/ active;
  }

  bool get hasRows =>
      totalForegroundMs > 0 ||
      fires.isNotEmpty ||
      grants.isNotEmpty ||
      why.isNotEmpty ||
      apps.isNotEmpty ||
      sites.isNotEmpty ||
      suggestions.isNotEmpty ||
      daily.any(
        (d) =>
            d.foregroundMs > 0 ||
            d.blocks > 0 ||
            d.apps.isNotEmpty ||
            d.sites.isNotEmpty,
      );
}

/// One usage day within the review week.
class ReviewDay {
  const ReviewDay({
    required this.shortLabel,
    required this.fullLabel,
    this.epochDay = 0,
    this.foregroundMs = 0,
    this.lateNightMs = 0,
    this.blocks = 0,
    this.grants = 0,
    this.tamper = 0,
    this.isToday = false,
    this.hourlyMs = const [],
    this.blockHours = const [],
    this.apps = const [],
    this.sites = const [],
  });

  final String shortLabel;
  final String fullLabel;
  final int epochDay;
  final int foregroundMs;
  final int lateNightMs;
  final int blocks;
  final int grants;
  final int tamper;
  final bool isToday;
  final List<int> hourlyMs;
  final List<int> blockHours;
  final List<AppUsageEntry> apps;
  final List<SiteUsageEntry> sites;

  int get totalOpens => apps.fold<int>(0, (sum, a) => sum + a.opens);
}

/// One ranked app row, either for the full week or a single day.
class AppUsageEntry {
  const AppUsageEntry({
    required this.appId,
    required this.name,
    required this.foregroundMs,
    this.opens = 0,
    this.blocks = 0,
    this.category,
    this.icon = Icons.apps_outlined,
    this.image,
    this.dailyMs = const [],
    this.hourlyMs = const [],
    this.hasRule = false,
  });

  final String appId;
  final String name;
  final int foregroundMs;
  final int opens;
  final int blocks;
  final String? category;
  final IconData icon;
  final Uint8List? image;

  /// Up to 7 daily foreground durations (ms) for this app across the week.
  final List<int> dailyMs;

  /// 24 hourly foreground durations (ms) for this app.
  final List<int> hourlyMs;

  /// Whether an active policy flow currently targets this app.
  final bool hasRule;
}

/// One website/domain usage entry extracted from browser samples.
class SiteUsageEntry {
  const SiteUsageEntry({
    required this.host,
    required this.foregroundMs,
    this.opens = 0,
  });

  final String host;
  final int foregroundMs;
  final int opens;
}

/// One category bucket for proportional breakdown.
class CategoryShare {
  const CategoryShare({
    required this.id,
    required this.label,
    required this.foregroundMs,
  });

  final String id;
  final String label;
  final int foregroundMs;
}

/// One rule that fired during the week.
class FireEntry {
  const FireEntry({
    required this.title,
    required this.blocks,
    required this.frictions,
    this.appId,
    this.icon = Icons.shield_outlined,
    this.image,
  });

  final String title;
  final int blocks;
  final int frictions;
  final String? appId;
  final IconData icon;
  final Uint8List? image;
}

/// One pass or unlock grant recorded during the week.
class GrantEntry {
  const GrantEntry({required this.reason, required this.when, this.dayIndex});

  final String reason;
  final String when;

  /// 0..6 for Monday..Sunday when known.
  final int? dayIndex;
}

/// One suggested quota limit proposed from usage.
class SuggestionEntry {
  const SuggestionEntry({
    required this.id,
    required this.title,
    required this.detail,
    this.appId,
    this.icon = Icons.apps_outlined,
    this.image,
  });

  final String id;
  final String title;
  final String detail;
  final String? appId;
  final IconData icon;
  final Uint8List? image;
}
