import 'package:flutter/material.dart';

import '../colors.dart';
import '../lockin_button.dart';
import '../lockin_pill.dart';
import '../section_label.dart';
import '../type.dart';
import 'metric_tile.dart';
import 'sheet_frame.dart';
import 'spark_area_chart.dart';

/// Reusable modal sheet showing detailed CPU/battery stats, trend chart,
/// linked rules/extensions, and an editor jump button for one resource.
class ResourceDetailSheet extends StatelessWidget {
  const ResourceDetailSheet({
    super.key,
    required this.icon,
    required this.title,
    required this.scopeLabel,
    required this.cpuLabel,
    required this.batteryLabel,
    required this.shareLabel,
    required this.runsLabel,
    this.tone = LockinTone.accent,
    this.trend = const [],
    this.linkedHeading,
    this.linkedLabels = const [],
    this.actionLabel,
    this.onAction,
    this.onDismiss,
  });

  final IconData icon;
  final String title;
  final String scopeLabel;
  final String cpuLabel;
  final String batteryLabel;
  final String shareLabel;
  final String runsLabel;
  final LockinTone tone;
  final List<SparkPoint> trend;
  final String? linkedHeading;
  final List<String> linkedLabels;
  final String? actionLabel;
  final VoidCallback? onAction;
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final cta = actionLabel;

    return LockinSheetFrame(
      icon: icon,
      iconTone: tone,
      title: title,
      subtitle: scopeLabel,
      onDismiss: onDismiss,
      footer: cta != null && onAction != null
          ? LockinButton(
              label: cta,
              icon: Icons.tune_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: onAction,
            )
          : null,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              Expanded(
                child: MetricTile(
                  label: 'Est. Battery',
                  value: batteryLabel,
                  tone: tone,
                ),
              ),
              const SizedBox(width: LockinSpace.sm),
              Expanded(
                child: MetricTile(label: 'CPU Time', value: cpuLabel),
              ),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
          Row(
            children: [
              Expanded(
                child: MetricTile(label: 'Share', value: shareLabel),
              ),
              const SizedBox(width: LockinSpace.sm),
              Expanded(
                child: MetricTile(label: 'Executions', value: runsLabel),
              ),
            ],
          ),
          if (trend.length >= 2) ...[
            const SizedBox(height: LockinSpace.lg),
            const SectionLabel(text: 'Activity Trend'),
            const SizedBox(height: LockinSpace.sm),
            SparkAreaChart(points: trend, tone: tone, height: 112, unit: 'mAh'),
          ],
          if (linkedLabels.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.lg),
            SectionLabel(text: linkedHeading ?? 'Connected To'),
            const SizedBox(height: LockinSpace.sm),
            Wrap(
              spacing: LockinSpace.sm,
              runSpacing: LockinSpace.sm,
              children: [
                for (final label in linkedLabels)
                  LockinPill(label: label, tone: LockinTone.neutral),
              ],
            ),
          ],
          if (linkedLabels.isEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            Text(
              'Measured via per-worker CPU timing and proportional energy model.',
              style: LockinType.small(palette).copyWith(color: palette.faint),
            ),
          ],
        ],
      ),
    );
  }
}
