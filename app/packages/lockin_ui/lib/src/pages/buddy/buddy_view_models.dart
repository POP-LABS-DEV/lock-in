import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';

/// Canonical accountability sharing categories matching `SharingPolicy`.
enum BuddyCategory {
  status(
    keyName: 'status',
    title: 'Device Status',
    shortTitle: 'Status',
    subtitle: 'Protection level, network, and device health',
    icon: Icons.monitor_heart_outlined,
  ),
  tamper(
    keyName: 'tamper',
    title: 'Tamper Alerts',
    shortTitle: 'Tamper',
    subtitle: 'Sent only when a tamper record exists',
    icon: Icons.gpp_maybe_outlined,
  ),
  dailyRollup(
    keyName: 'daily_rollup',
    title: 'Daily Rollup',
    shortTitle: 'Daily rollup',
    subtitle: 'Daily screen time, top apps, and block counts',
    icon: Icons.bar_chart_rounded,
  ),
  insights(
    keyName: 'insights',
    title: 'Usage Insights',
    shortTitle: 'Insights',
    subtitle: '7-day trends and 24-hour activity rhythm',
    icon: Icons.auto_awesome_outlined,
  ),
  grantRequests(
    keyName: 'grant_requests',
    title: 'Grant Requests',
    shortTitle: 'Grant requests',
    subtitle: 'Night unlocks, install asks, and edit approvals',
    icon: Icons.vpn_key_outlined,
  ),
  buddyVisibleBlocks(
    keyName: 'buddy_visible_blocks',
    title: 'Buddy-Visible Blocks',
    shortTitle: 'Blocks',
    subtitle: 'Time, rule, and app. Never screenshots.',
    icon: Icons.block_rounded,
  ),
  weeklyReview(
    keyName: 'weekly_review',
    title: 'Weekly Review',
    shortTitle: 'Weekly review',
    subtitle: 'Fired rules, unlock reasons, and reflection',
    icon: Icons.calendar_view_week_outlined,
  ),
  browsingAndSearches(
    keyName: 'browsing_and_searches',
    title: 'Browsing & Searches',
    shortTitle: 'Browsing',
    subtitle: 'Visited URLs, search queries, and DNS lookups',
    icon: Icons.travel_explore_rounded,
  ),
  dailyMetrics(
    keyName: 'daily_metrics',
    title: 'Daily Metrics',
    shortTitle: 'Metrics',
    subtitle: 'Workouts, gym, calories, heart rate, places, and daily signals',
    icon: Icons.fitness_center_rounded,
  );

  const BuddyCategory({
    required this.keyName,
    required this.title,
    required this.shortTitle,
    required this.subtitle,
    required this.icon,
  });

  final String keyName;
  final String title;
  final String shortTitle;
  final String subtitle;
  final IconData icon;
}

class BuddyPartnerChipView {
  const BuddyPartnerChipView({
    required this.id,
    required this.name,
    this.avatarBytes,
    this.hasPendingRequest = false,
    this.selected = false,
  });

  final String id;
  final String name;
  final Uint8List? avatarBytes;
  final bool hasPendingRequest;
  final bool selected;
}

class BuddyDeviceStatusView {
  const BuddyDeviceStatusView({
    required this.deviceName,
    required this.levelTitle,
    required this.healthy,
    required this.deviceOwner,
    required this.accessibilityEnabled,
    required this.networkLabel,
    required this.networkHealthy,
    this.degraded = const [],
    this.updatedLabel = '',
  });

  final String deviceName;
  final String levelTitle;
  final bool healthy;
  final bool deviceOwner;
  final bool accessibilityEnabled;
  final String networkLabel;
  final bool networkHealthy;
  final List<String> degraded;
  final String updatedLabel;
}

class BuddyTamperItemView {
  const BuddyTamperItemView({
    required this.what,
    required this.detail,
    required this.deviceName,
    required this.whenLabel,
  });

  final String what;
  final String detail;
  final String deviceName;
  final String whenLabel;
}

class BuddyAppUsageView {
  const BuddyAppUsageView({
    required this.appId,
    required this.label,
    required this.foregroundMs,
    this.opens = 0,
  });

  final String appId;
  final String label;
  final int foregroundMs;
  final int opens;
}

class BuddyRollupDayView {
  const BuddyRollupDayView({
    required this.dayLabel,
    required this.foregroundMs,
    required this.blocks,
    required this.grants,
    required this.tamper,
    required this.lateNightMs,
    this.topApps = const [],
    this.isToday = false,
  });

  final String dayLabel;
  final int foregroundMs;
  final int blocks;
  final int grants;
  final int tamper;
  final int lateNightMs;
  final List<BuddyAppUsageView> topApps;
  final bool isToday;
}

class BuddyBlockItemView {
  const BuddyBlockItemView({
    required this.ruleTitle,
    required this.appLabel,
    required this.deviceName,
    required this.timeLabel,
    this.sourceLabel = '',
  });

  final String ruleTitle;
  final String appLabel;
  final String deviceName;
  final String timeLabel;
  final String sourceLabel;
}

class BuddyReviewRuleView {
  const BuddyReviewRuleView({
    required this.title,
    required this.blocks,
    required this.frictions,
  });

  final String title;
  final int blocks;
  final int frictions;
}

class BuddyReviewReasonView {
  const BuddyReviewReasonView({required this.reason, required this.whenLabel});

  final String reason;
  final String whenLabel;
}

class BuddyWeeklyReviewView {
  const BuddyWeeklyReviewView({
    required this.weekLabel,
    this.firedRules = const [],
    this.grantReasons = const [],
    this.whyAnswers = const [],
    this.reflection = '',
  });

  final String weekLabel;
  final List<BuddyReviewRuleView> firedRules;
  final List<BuddyReviewReasonView> grantReasons;
  final List<String> whyAnswers;
  final String reflection;

  bool get isEmpty =>
      firedRules.isEmpty &&
      grantReasons.isEmpty &&
      whyAnswers.isEmpty &&
      reflection.trim().isEmpty;
}

enum BuddyBrowsingKind { page, search, dns }

/// One browsing visit, search query, or DNS lookup shared with a buddy.
class BuddyBrowsingItem {
  const BuddyBrowsingItem({
    required this.title,
    required this.subtitle,
    required this.time,
    this.isSearch = false,
    this.kind = BuddyBrowsingKind.page,
    this.deviceName = '',
  });

  final String title;
  final String subtitle;
  final String time;
  final bool isSearch;
  final BuddyBrowsingKind kind;
  final String deviceName;
}

class BuddyMetricItemView {
  const BuddyMetricItemView({
    required this.label,
    required this.value,
    this.detail = '',
    this.icon = Icons.insights_outlined,
    this.tone = LockinTone.neutral,
  });

  final String label;
  final String value;
  final String detail;
  final IconData icon;
  final LockinTone tone;
}

class BuddyMetricGroupView {
  const BuddyMetricGroupView({required this.title, this.items = const []});

  final String title;
  final List<BuddyMetricItemView> items;
}

class BuddyMetricCheckInView {
  const BuddyMetricCheckInView({
    required this.timeLabel,
    required this.summary,
    this.deviceName = '',
  });

  final String timeLabel;
  final String summary;
  final String deviceName;
}

class BuddyMetricsOverviewView {
  const BuddyMetricsOverviewView({
    this.highlights = const [],
    this.groups = const [],
    this.timeline = const [],
    this.updatedLabel = '',
  });

  final List<BuddyMetricItemView> highlights;
  final List<BuddyMetricGroupView> groups;
  final List<BuddyMetricCheckInView> timeline;
  final String updatedLabel;

  bool get isEmpty => highlights.isEmpty && groups.isEmpty && timeline.isEmpty;
}

/// Complete view snapshot of what a linked partner is sharing with you.
class BuddyFeedSnapshot {
  const BuddyFeedSnapshot({
    this.partnerSharing,
    this.devices = const [],
    this.tampers = const [],
    this.dailyRollups = const [],
    this.hourlyMs = const [],
    this.blocks = const [],
    this.weeklyReview,
    this.browsing = const [],
    this.metrics,
    this.pastDecisionsCount = 0,
  });

  /// Null when partner has not yet broadcast a `SharingPolicy` blob (older build).
  final Map<BuddyCategory, bool>? partnerSharing;
  final List<BuddyDeviceStatusView> devices;
  final List<BuddyTamperItemView> tampers;
  final List<BuddyRollupDayView> dailyRollups;
  final List<int> hourlyMs;
  final List<BuddyBlockItemView> blocks;
  final BuddyWeeklyReviewView? weeklyReview;
  final List<BuddyBrowsingItem> browsing;
  final BuddyMetricsOverviewView? metrics;
  final int pastDecisionsCount;

  bool isCategoryOn(BuddyCategory category) {
    final explicit = partnerSharing;
    if (explicit != null) return explicit[category] ?? false;
    // Legacy fallback: infer ON if any data for that category arrived.
    return switch (category) {
      BuddyCategory.status => devices.isNotEmpty,
      BuddyCategory.tamper => tampers.isNotEmpty,
      BuddyCategory.dailyRollup => dailyRollups.isNotEmpty,
      BuddyCategory.insights =>
        hourlyMs.any((v) => v > 0) || dailyRollups.length > 1,
      BuddyCategory.grantRequests => true,
      BuddyCategory.buddyVisibleBlocks => blocks.isNotEmpty,
      BuddyCategory.weeklyReview =>
        weeklyReview != null && !weeklyReview!.isEmpty,
      BuddyCategory.browsingAndSearches => browsing.isNotEmpty,
      BuddyCategory.dailyMetrics => metrics != null && !metrics!.isEmpty,
    };
  }

  List<BuddyCategory> get offCategories {
    final explicit = partnerSharing;
    if (explicit == null) return const [];
    return [
      for (final c in BuddyCategory.values)
        if (!(explicit[c] ?? false)) c,
    ];
  }

  int get onCount => BuddyCategory.values.where((c) => isCategoryOn(c)).length;
}
