import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';

/// One metric inside [KpiGrid].
class KpiMetric {
  const KpiMetric({
    required this.label,
    required this.value,
    this.tone = LockinTone.neutral,
    this.detail,
  });

  final String label;
  final String value;
  final LockinTone tone;
  final String? detail;
}

/// Dense multi-column KPI strip with tabular numerals and hairline dividers.
class KpiGrid extends StatelessWidget {
  const KpiGrid({super.key, required this.metrics, this.compact = false});

  final List<KpiMetric> metrics;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (metrics.isEmpty) return const SizedBox.shrink();
    return Container(
      padding: EdgeInsets.symmetric(
        horizontal: compact ? 6 : 8,
        vertical: compact ? 10 : 12,
      ),
      decoration: BoxDecoration(
        color: palette.surfaceHigh.withValues(alpha: 0.55),
        borderRadius: BorderRadius.circular(LockinRadius.control),
        border: Border.all(color: palette.line.withValues(alpha: 0.85)),
      ),
      child: IntrinsicHeight(
        child: Row(
          children: [
            for (var i = 0; i < metrics.length; i++) ...[
              if (i > 0)
                Container(
                  width: 1,
                  margin: const EdgeInsets.symmetric(vertical: 4),
                  color: palette.line,
                ),
              Expanded(
                child: _KpiCell(
                  metric: metrics[i],
                  palette: palette,
                  compact: compact,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _KpiCell extends StatelessWidget {
  const _KpiCell({
    required this.metric,
    required this.palette,
    required this.compact,
  });

  final KpiMetric metric;
  final LockinPalette palette;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final valueColor = metric.tone == LockinTone.neutral
        ? palette.text
        : palette.tone(metric.tone);
    final detail = metric.detail;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          FittedBox(
            fit: BoxFit.scaleDown,
            child: Text(
              metric.value,
              maxLines: 1,
              style: LockinType.numeral(palette)
                  .copyWith(fontSize: compact ? 16 : 19, color: valueColor),
            ),
          ),
          const SizedBox(height: 3),
          Text(
            metric.label.toUpperCase(),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
            style: LockinType.caption(palette)
                .copyWith(fontSize: 9.5, letterSpacing: 0.8),
          ),
          if (detail != null && detail.isNotEmpty) ...[
            const SizedBox(height: 2),
            Text(
              detail,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              textAlign: TextAlign.center,
              style: LockinType.small(palette)
                  .copyWith(fontSize: 10, color: palette.faint),
            ),
          ],
        ],
      ),
    );
  }
}
