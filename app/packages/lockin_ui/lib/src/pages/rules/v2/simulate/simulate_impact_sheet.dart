import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/charts/daily_diff_bar_chart.dart';
import '../../../../components/charts/duration_label.dart';
import '../../../../components/charts/hourly_diff_rhythm_chart.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_card.dart';
import '../../../../lockin_pill.dart';
import '../../../../notice_banner.dart';
import '../../../../type.dart';
import '../models/simulate_impact_data.dart';

/// Single collapsed Simulate Impact view replaying a rule against past usage
/// and showing a before/after diff styled directly after Lock-In's Review screen.
class SimulateImpactSheet extends StatelessWidget {
  const SimulateImpactSheet({
    super.key,
    required this.data,
    this.onClose,
    this.onApply,
  });

  final SimulateImpactData data;
  final VoidCallback? onClose;
  final VoidCallback? onApply;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isWide = MediaQuery.sizeOf(context).width >= 840;

    Widget content = ListView(
      padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
      children: [
        Text(
          '${data.ruleTitle} · Replayed against your past week',
          style: LockinType.body(palette).copyWith(fontSize: 13.5),
        ),
        const SizedBox(height: 16),
        LockinCard(
          glow: palette.ok,
          padding: const EdgeInsets.all(16),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'PROJECTED 7-DAY TOTAL',
                      style: LockinType.caption(palette).copyWith(
                        fontSize: 11,
                        letterSpacing: 1.0,
                        color: palette.muted,
                      ),
                    ),
                  ),
                  LockinPill(
                    icon: Icons.south_rounded,
                    label:
                        '−${formatDurationMs(data.savedTotalMs)} (−${data.savedPercent}%)',
                    tone: LockinTone.ok,
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Row(
                crossAxisAlignment: CrossAxisAlignment.baseline,
                textBaseline: TextBaseline.alphabetic,
                children: [
                  Text(
                    formatDurationMs(data.projectedTotalMs),
                    style: LockinType.numeral(palette)
                        .copyWith(fontSize: 28, fontWeight: FontWeight.w700),
                  ),
                  const SizedBox(width: 10),
                  Text(
                    'was ${formatDurationMs(data.actualTotalMs)}',
                    style: LockinType.body(palette).copyWith(fontSize: 14),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              Row(
                children: [
                  Expanded(
                    child: _KpiBox(
                      value: formatDurationMs(data.newDailyAvgMs),
                      label: 'NEW AVG',
                      valueColor: palette.text,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiBox(
                      value: '${data.blocksTriggered}',
                      label: 'BLOCKS',
                      valueColor: palette.danger,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiBox(
                      value: '${data.alarmsRung}',
                      label: 'ALARMS',
                      valueColor: palette.accent,
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 14),
        LockinCard(
          padding: const EdgeInsets.fromLTRB(16, 15, 16, 14),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'Daily Screen Time · Diff',
                      style: LockinType.title(palette).copyWith(fontSize: 15.5),
                    ),
                  ),
                  LockinPill(
                    label: 'New avg ${formatDurationMs(data.newDailyAvgMs)}',
                    tone: LockinTone.accent,
                  ),
                ],
              ),
              const SizedBox(height: 10),
              DailyDiffBarChart(days: data.dailyBars),
            ],
          ),
        ),
        const SizedBox(height: 14),
        LockinCard(
          padding: const EdgeInsets.fromLTRB(16, 15, 16, 14),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      '24-Hour Rhythm · Impact',
                      style: LockinType.title(palette).copyWith(fontSize: 15.5),
                    ),
                  ),
                  if (data.rhythmBadge != null)
                    LockinPill(label: data.rhythmBadge!, tone: LockinTone.ok),
                ],
              ),
              const SizedBox(height: 10),
              HourlyDiffRhythmChart(points: data.hourlyPoints),
            ],
          ),
        ),
        if (data.appShifts.isNotEmpty) ...[
          const SizedBox(height: 14),
          LockinCard(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            child: Column(
              children: [
                for (var i = 0; i < data.appShifts.length; i++) ...[
                  if (i > 0) ...[
                    const SizedBox(height: 12),
                    Divider(color: palette.line, height: 1),
                    const SizedBox(height: 12),
                  ],
                  _AppShiftRow(shift: data.appShifts[i]),
                ],
              ],
            ),
          ),
        ],
      ],
    );

    if (isWide) {
      content = Align(
        alignment: Alignment.topCenter,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 680),
          child: content,
        ),
      );
    }

    return Material(
      color: palette.background,
      child: Column(
        children: [
          SafeArea(
            bottom: false,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(12, 12, 20, 6),
              child: Row(
                children: [
                  if (onClose != null)
                    IconButton(
                      onPressed: onClose,
                      icon: Icon(Icons.close_rounded, color: palette.text),
                      constraints: const BoxConstraints.tightFor(
                        width: 40,
                        height: 40,
                      ),
                    ),
                  const SizedBox(width: 4),
                  Expanded(
                    child: Text(
                      'Simulate Impact',
                      style: LockinType.hero(palette).copyWith(fontSize: 22),
                    ),
                  ),
                  if (data.unavailableReason == null)
                    LockinPill(label: data.windowLabel),
                ],
              ),
            ),
          ),
          Expanded(
            child: switch (data.unavailableReason) {
              final reason? => ListView(
                padding: const EdgeInsets.all(20),
                children: [
                  Text(data.ruleTitle, style: LockinType.title(palette)),
                  const SizedBox(height: 12),
                  NoticeBanner(tone: NoticeTone.info, message: reason),
                ],
              ),
              null => content,
            },
          ),
          if (onApply != null)
            DecoratedBox(
              decoration: BoxDecoration(
                color: palette.background,
                border: Border(top: BorderSide(color: palette.line)),
              ),
              child: SafeArea(
                top: false,
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(20, 12, 20, 16),
                  child: SizedBox(
                    width: double.infinity,
                    child: LockinButton(
                      label: 'Save & Apply Rule',
                      onPressed: onApply,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _KpiBox extends StatelessWidget {
  const _KpiBox({
    required this.value,
    required this.label,
    required this.valueColor,
  });

  final String value;
  final String label;
  final Color valueColor;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 8),
      decoration: BoxDecoration(
        color: palette.background.withValues(alpha: 0.72),
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.line),
      ),
      child: Column(
        children: [
          Text(
            value,
            style: LockinType.title(palette).copyWith(
              fontSize: 16,
              fontWeight: FontWeight.w700,
              color: valueColor,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
          const SizedBox(height: 2),
          Text(
            label,
            style: LockinType.caption(palette)
                .copyWith(fontSize: 10.5, color: palette.muted),
          ),
        ],
      ),
    );
  }
}

class _AppShiftRow extends StatelessWidget {
  const _AppShiftRow({required this.shift});

  final AppShiftDatum shift;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final badgeColor = shift.badgeColor ?? palette.surfaceHigh;
    return Row(
      children: [
        Container(
          width: 30,
          height: 30,
          decoration: BoxDecoration(
            color: badgeColor,
            borderRadius: BorderRadius.circular(9),
            border: shift.badgeColor == null
                ? Border.all(color: palette.line)
                : null,
          ),
          alignment: Alignment.center,
          child: Icon(
            shift.icon,
            size: 16,
            color: shift.badgeColor == null ? palette.text : Colors.white,
          ),
        ),
        const SizedBox(width: 10),
        Expanded(
          child: Text(
            shift.label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.title(palette).copyWith(fontSize: 14.5),
          ),
        ),
        Text(
          formatDurationMs(shift.actualMs),
          style: LockinType.small(palette).copyWith(
            fontSize: 13,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 4),
          child: Icon(
            Icons.arrow_forward_rounded,
            size: 13,
            color: palette.faint,
          ),
        ),
        Text(
          formatDurationMs(shift.projectedMs),
          style: LockinType.small(palette).copyWith(
            fontSize: 13,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
        const SizedBox(width: 8),
        Text(
          '−${formatDurationMs(shift.savedMs)}',
          style: LockinType.small(palette).copyWith(
            fontSize: 13,
            fontWeight: FontWeight.w700,
            color: palette.ok,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
      ],
    );
  }
}
