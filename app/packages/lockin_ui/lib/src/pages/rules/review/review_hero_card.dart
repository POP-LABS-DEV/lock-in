import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../components/charts/duration_label.dart';
import '../../../components/charts/kpi_grid.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../type.dart';
import '../review_week.dart';

/// Hero summary card at the top of `ReviewScreen`, adapting smoothly between
/// full-week overview and a selected single day.
class ReviewHeroCard extends StatelessWidget {
  const ReviewHeroCard({super.key, required this.week, this.selectedDay});

  final ReviewWeek week;
  final ReviewDay? selectedDay;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final day = selectedDay;

    final totalMs = day?.foregroundMs ?? week.totalForegroundMs;
    final lateMs = day?.lateNightMs ?? week.totalLateNightMs;
    final blocks = day?.blocks ?? week.totalBlocks;
    final passes = day?.grants ?? week.grants.length;
    final scopeTitle = day == null
        ? (week.weekLabel.isEmpty
              ? 'Last 7 Days'
              : 'Last 7 Days · ${week.weekLabel}')
        : (day.isToday ? '${day.fullLabel} · Today' : day.fullLabel);

    final delta = _deltaPill(day: day, totalMs: totalMs);

    final metrics = <KpiMetric>[
      if (day == null)
        KpiMetric(
          label: 'Daily Avg',
          value: formatDurationMs(week.dailyAverageMs),
        )
      else
        KpiMetric(label: 'Opens', value: '${day.totalOpens}'),
      KpiMetric(
        label: 'Blocks',
        value: '$blocks',
        tone: blocks > 0 ? LockinTone.danger : LockinTone.neutral,
      ),
      KpiMetric(
        label: 'Passes',
        value: '$passes',
        tone: passes > 0 ? LockinTone.info : LockinTone.neutral,
      ),
      KpiMetric(
        label: 'Late Night',
        value: formatDurationMs(lateMs),
        tone: lateMs > 0 ? LockinTone.info : LockinTone.neutral,
      ),
    ];

    return LockinCard(
      glow: palette.accent,
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  scopeTitle.toUpperCase(),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.caption(palette)
                      .copyWith(letterSpacing: 0.9),
                ),
              ),
              if (delta != null)
                LockinPill(
                  label: delta.label,
                  icon: delta.icon,
                  tone: delta.tone,
                ),
            ],
          ),
          const SizedBox(height: 8),
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text(
                formatDurationMs(totalMs),
                style: LockinType.numeral(palette).copyWith(
                  fontSize: 34,
                  fontWeight: FontWeight.w700,
                  letterSpacing: -1.0,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  day == null
                      ? _weekContextLine(week)
                      : _dayContextLine(day, week.dailyAverageMs),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette)
                      .copyWith(color: palette.faint),
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          KpiGrid(metrics: metrics, compact: true),
        ],
      ),
    );
  }

  ({String label, IconData icon, LockinTone tone})? _deltaPill({
    required ReviewDay? day,
    required int totalMs,
  }) {
    if (day == null) {
      final prev = week.previousWeekMs;
      if (prev <= 0 || totalMs <= 0) return null;
      final pct = (((totalMs - prev) / prev) * 100).round();
      if (pct == 0) {
        return (
          label: 'Same as prior 7d',
          icon: Icons.remove_rounded,
          tone: LockinTone.neutral,
        );
      }
      final sign = pct > 0 ? '+' : '';
      return (
        label: '$sign$pct% vs prior 7d',
        icon: pct < 0
            ? Icons.arrow_downward_rounded
            : Icons.arrow_upward_rounded,
        tone: pct < 0 ? LockinTone.ok : LockinTone.danger,
      );
    }
    final avg = week.dailyAverageMs;
    if (avg <= 0 || totalMs <= 0) return null;
    final pct = (((totalMs - avg) / avg) * 100).round();
    if (pct == 0) {
      return (
        label: 'At daily avg',
        icon: Icons.remove_rounded,
        tone: LockinTone.neutral,
      );
    }
    final sign = pct > 0 ? '+' : '';
    return (
      label: '$sign$pct% vs avg',
      icon: pct < 0 ? Icons.arrow_downward_rounded : Icons.arrow_upward_rounded,
      tone: pct < 0 ? LockinTone.ok : LockinTone.danger,
    );
  }

  String _weekContextLine(ReviewWeek week) {
    final parts = <String>[];
    final opens = week.totalOpens;
    if (opens > 0) parts.add('$opens opens');
    final days = week.activeDaysCount;
    if (days > 0) parts.add('$days ${days == 1 ? 'day' : 'days'} tracked');
    return parts.join(' · ');
  }

  String _dayContextLine(ReviewDay day, int avgMs) {
    if (avgMs <= 0) return 'screen time';
    return 'avg ${formatDurationMs(avgMs)}/day';
  }
}
