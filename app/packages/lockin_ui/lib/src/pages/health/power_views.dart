import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/optimization_card.dart';
import '../../components/spark_area_chart.dart';
import '../../components/stacked_breakdown_bar.dart';

enum PowerWindowOption { hour1, hours24, days7 }

enum PowerBreakdownTab { extensions, features, rules }

enum PowerSortMode { battery, cpu }

class BatterySummaryView {
  const BatterySummaryView({
    required this.shareLabel,
    required this.detailLabel,
    required this.impactLabel,
    this.tone = LockinTone.ok,
    this.suggestionCount = 0,
  });

  final String shareLabel;
  final String detailLabel;
  final String impactLabel;
  final LockinTone tone;
  final int suggestionCount;
}

class ResourceItemView {
  const ResourceItemView({
    required this.id,
    required this.title,
    required this.subtitle,
    required this.scopeLabel,
    required this.icon,
    required this.cpuMs,
    required this.cpuLabel,
    required this.estimatedMah,
    required this.batteryLabel,
    required this.sharePct,
    required this.runsLabel,
    this.tone = LockinTone.accent,
    this.linkedHeading,
    this.linkedLabels = const [],
    this.trend = const [],
    this.actionLabel,
    this.deepLinkRoute = '',
    this.deepLinkArg = '',
  });

  final String id;
  final String title;
  final String subtitle;
  final String scopeLabel;
  final IconData icon;
  final int cpuMs;
  final String cpuLabel;
  final double estimatedMah;
  final String batteryLabel;
  final double sharePct;
  final String runsLabel;
  final LockinTone tone;
  final String? linkedHeading;
  final List<String> linkedLabels;
  final List<SparkPoint> trend;
  final String? actionLabel;
  final String deepLinkRoute;
  final String deepLinkArg;
}

class OptimizationItemView {
  const OptimizationItemView({
    required this.id,
    required this.title,
    required this.summary,
    required this.impactLabel,
    required this.estimatedSavingsPct,
    required this.icon,
    required this.kind,
    this.prefKey = '',
    this.applied = false,
    this.actionLabel,
    this.deepLinkRoute = '',
    this.deepLinkArg = '',
  });

  final String id;
  final String title;
  final String summary;
  final String impactLabel;
  final int estimatedSavingsPct;
  final IconData icon;
  final OptimizationCardKind kind;
  final String prefKey;
  final bool applied;
  final String? actionLabel;
  final String deepLinkRoute;
  final String deepLinkArg;
}

class BatteryScreenView {
  const BatteryScreenView({
    required this.window,
    required this.batteryShareLabel,
    required this.estimatedMahLabel,
    required this.impactLabel,
    required this.impactTone,
    required this.cpuTimeLabel,
    required this.wakeGpsLabel,
    required this.topDriverLabel,
    required this.optimizationCount,
    required this.potentialSavingsLabel,
    this.middleStatLabel = 'GPS / Wake',
    this.sampledSpanLabel,
    this.isDesktop = false,
    this.timeline = const [],
    this.slices = const [],
    this.extensions = const [],
    this.features = const [],
    this.rules = const [],
    this.warmingUp = false,
    this.batteryUnrestricted = true,
    this.energyMeasured = false,
  });

  final PowerWindowOption window;
  final String batteryShareLabel;
  final String estimatedMahLabel;
  final String impactLabel;
  final LockinTone impactTone;
  final String cpuTimeLabel;
  final String middleStatLabel;
  final String wakeGpsLabel;
  final String topDriverLabel;
  final String? sampledSpanLabel;
  final bool isDesktop;
  final int optimizationCount;
  final String potentialSavingsLabel;
  final List<SparkPoint> timeline;
  final List<BreakdownSlice> slices;
  final List<ResourceItemView> extensions;
  final List<ResourceItemView> features;
  final List<ResourceItemView> rules;
  final bool warmingUp;
  final bool batteryUnrestricted;

  /// Milliamp-hours came from this phone's UID power profile.
  final bool energyMeasured;
}
