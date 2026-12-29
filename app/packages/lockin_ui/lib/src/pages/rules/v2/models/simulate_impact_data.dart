import 'package:flutter/material.dart';

import '../../../../components/charts/daily_diff_bar_chart.dart';
import '../../../../components/charts/hourly_diff_rhythm_chart.dart';

/// Per-app before/after projection row inside [SimulateImpactData].
class AppShiftDatum {
  const AppShiftDatum({
    required this.label,
    required this.actualMs,
    required this.projectedMs,
    this.icon = Icons.apps_rounded,
    this.badgeColor,
  });

  final String label;
  final int actualMs;
  final int projectedMs;
  final IconData icon;
  final Color? badgeColor;

  int get savedMs => actualMs > projectedMs ? actualMs - projectedMs : 0;
}

/// Immutable data payload for the collapsed `SimulateImpactSheet`.
class SimulateImpactData {
  const SimulateImpactData({
    required this.ruleTitle,
    required this.actualTotalMs,
    required this.projectedTotalMs,
    required this.newDailyAvgMs,
    required this.blocksTriggered,
    required this.alarmsRung,
    this.buddyAlerts = 0,
    this.windowLabel = 'Last 7 days',
    this.rhythmBadge,
    required this.dailyBars,
    required this.hourlyPoints,
    this.appShifts = const [],
  }) : unavailableReason = null;

  const SimulateImpactData.unavailable({
    required this.ruleTitle,
    required String reason,
  }) : unavailableReason = reason,
       actualTotalMs = 0,
       projectedTotalMs = 0,
       newDailyAvgMs = 0,
       blocksTriggered = 0,
       alarmsRung = 0,
       buddyAlerts = 0,
       windowLabel = '',
       rhythmBadge = null,
       dailyBars = const [],
       hourlyPoints = const [],
       appShifts = const [];

  final String ruleTitle;
  final String? unavailableReason;
  final int actualTotalMs;
  final int projectedTotalMs;
  final int newDailyAvgMs;
  final int blocksTriggered;
  final int alarmsRung;
  final int buddyAlerts;
  final String windowLabel;
  final String? rhythmBadge;
  final List<DailyDiffBarDatum> dailyBars;
  final List<HourlyDiffDatum> hourlyPoints;
  final List<AppShiftDatum> appShifts;

  int get savedTotalMs =>
      actualTotalMs > projectedTotalMs ? actualTotalMs - projectedTotalMs : 0;

  int get savedPercent =>
      actualTotalMs <= 0 ? 0 : ((savedTotalMs / actualTotalMs) * 100).round();
}
