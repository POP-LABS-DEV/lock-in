import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/charts/daily_bar_chart.dart';
import '../../components/charts/duration_label.dart';
import '../../components/charts/hourly_activity_chart.dart';
import '../../components/charts/kpi_grid.dart';
import '../../components/charts/ranked_app_row.dart';
import '../../components/empty_state.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../section_label.dart';
import 'buddy_view_models.dart';

/// Interactive Daily Rollup & 7-Day Insights detail screen for a linked buddy.
class BuddyUsageDetailScreen extends StatefulWidget {
  const BuddyUsageDetailScreen({
    super.key,
    required this.partnerName,
    required this.days,
    this.hourlyMs = const [],
    this.showHourly = true,
    this.onBack,
  });

  final String partnerName;
  final List<BuddyRollupDayView> days;
  final List<int> hourlyMs;
  final bool showHourly;
  final VoidCallback? onBack;

  @override
  State<BuddyUsageDetailScreen> createState() => _BuddyUsageDetailScreenState();
}

class _BuddyUsageDetailScreenState extends State<BuddyUsageDetailScreen> {
  int? _selectedDay;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final days = widget.days;
    final hasAny = days.isNotEmpty || widget.hourlyMs.any((v) => v > 0);
    final idx =
        _selectedDay != null &&
            _selectedDay! >= 0 &&
            _selectedDay! < days.length
        ? _selectedDay
        : (days.isEmpty ? null : days.length - 1);
    final activeDay = idx == null ? null : days[idx];

    final weekTotalMs = days.fold<int>(0, (s, d) => s + d.foregroundMs);
    final weekBlocks = days.fold<int>(0, (s, d) => s + d.blocks);
    final weekGrants = days.fold<int>(0, (s, d) => s + d.grants);
    final weekLateMs = days.fold<int>(0, (s, d) => s + d.lateNightMs);

    final shownMs = activeDay?.foregroundMs ?? weekTotalMs;
    final shownBlocks = activeDay?.blocks ?? weekBlocks;
    final shownGrants = activeDay?.grants ?? weekGrants;
    final shownLate = activeDay?.lateNightMs ?? weekLateMs;

    return LockinScaffold(
      title: '${widget.partnerName} · Usage',
      onBack: widget.onBack,
      body: !hasAny
          ? Padding(
              padding: const EdgeInsets.all(20),
              child: LockinEmptyState(
                icon: Icons.bar_chart_rounded,
                title: 'No Usage Rollups Yet',
                body:
                    'Daily rollups and 24-hour rhythm will appear here once ${widget.partnerName} syncs.',
              ),
            )
          : LockinList(
              children: [
                KpiGrid(
                  metrics: [
                    KpiMetric(
                      label: activeDay == null
                          ? '7-Day Total'
                          : activeDay.dayLabel,
                      value: formatDurationMs(shownMs),
                      tone: LockinTone.accent,
                    ),
                    KpiMetric(
                      label: 'Blocks',
                      value: '$shownBlocks',
                      tone: shownBlocks > 0
                          ? LockinTone.info
                          : LockinTone.neutral,
                    ),
                    KpiMetric(
                      label: 'Unlocks',
                      value: '$shownGrants',
                      tone: LockinTone.neutral,
                    ),
                    KpiMetric(
                      label: 'Late Night',
                      value: formatDurationMs(shownLate),
                      tone: shownLate > 0
                          ? LockinTone.danger
                          : LockinTone.neutral,
                    ),
                  ],
                ),
                if (days.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Daily Screen Time',
                    trailing: 'Tap a day',
                  ),
                  LockinCard(
                    padding: const EdgeInsets.all(14),
                    child: DailyBarChart(
                      selectedIndex: idx,
                      onSelectDay: (i) => setState(() => _selectedDay = i),
                      days: [
                        for (final d in days)
                          DailyBarDatum(
                            label: d.dayLabel,
                            foregroundMs: d.foregroundMs,
                            lateNightMs: d.lateNightMs,
                            blocks: d.blocks,
                            isToday: d.isToday,
                          ),
                      ],
                    ),
                  ),
                ],
                if (widget.showHourly && widget.hourlyMs.any((v) => v > 0)) ...[
                  const SectionLabel(text: '24-Hour Rhythm'),
                  LockinCard(
                    padding: const EdgeInsets.all(14),
                    child: HourlyActivityChart(
                      hoursMs: widget.hourlyMs,
                      title: 'Activity by Hour',
                      subtitle: 'Drag to inspect peak usage hours',
                    ),
                  ),
                ],
                if (activeDay != null && activeDay.topApps.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Top Apps · ${activeDay.dayLabel}',
                    trailing: '${activeDay.topApps.length}',
                  ),
                  LockinCard(
                    padding: EdgeInsets.zero,
                    child: Column(
                      children: [
                        for (var i = 0; i < activeDay.topApps.length; i++) ...[
                          if (i > 0) Divider(height: 1, color: palette.line),
                          RankedAppRow(
                            name: activeDay.topApps[i].label,
                            foregroundMs: activeDay.topApps[i].foregroundMs,
                            share: activeDay.foregroundMs <= 0
                                ? 0
                                : activeDay.topApps[i].foregroundMs /
                                      activeDay.foregroundMs,
                            opens: activeDay.topApps[i].opens,
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ],
            ),
    );
  }
}
