import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/charts/kpi_grid.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';

/// Review-style hero summarizing currently blocked items, tightest limits, and upcoming blocks.
class ActiveBlocksHero extends StatelessWidget {
  const ActiveBlocksHero({
    super.key,
    required this.blockedCount,
    required this.quotaCount,
    required this.upcomingCount,
    required this.headline,
    required this.subtitle,
    this.tightestLabel,
  });

  final int blockedCount;
  final int quotaCount;
  final int upcomingCount;
  final String headline;
  final String subtitle;
  final String? tightestLabel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final hasBlocks = blockedCount > 0;
    final statusLabel = hasBlocks
        ? '$blockedCount ${blockedCount == 1 ? 'block' : 'blocks'}'
        : (quotaCount > 0 ? '$quotaCount active' : 'Clear');
    final statusTone = hasBlocks
        ? LockinTone.danger
        : (quotaCount > 0 ? LockinTone.accent : LockinTone.ok);

    return LockinCard(
      glow: palette.accent,
      padding: const EdgeInsets.fromLTRB(16, 13, 16, 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'RIGHT NOW',
                  style: LockinType.caption(palette)
                      .copyWith(letterSpacing: 0.9),
                ),
              ),
              LockinPill(label: statusLabel, tone: statusTone, dot: hasBlocks),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            headline,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.numeral(palette).copyWith(
              fontSize: 26,
              fontWeight: FontWeight.w700,
              letterSpacing: -0.6,
            ),
          ),
          if (subtitle.isNotEmpty) ...[
            const SizedBox(height: 3),
            Text(
              subtitle,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette)
                  .copyWith(fontSize: 12.5, color: palette.faint),
            ),
          ],
          const SizedBox(height: 10),
          KpiGrid(
            compact: true,
            metrics: [
              KpiMetric(
                label: 'Blocked',
                value: '$blockedCount',
                tone: blockedCount > 0 ? LockinTone.danger : LockinTone.neutral,
              ),
              KpiMetric(
                label: 'Limits',
                value: '$quotaCount',
                tone: quotaCount > 0 ? LockinTone.accent : LockinTone.neutral,
              ),
              KpiMetric(
                label: 'Coming up',
                value: '$upcomingCount',
                tone: upcomingCount > 0 ? LockinTone.info : LockinTone.neutral,
              ),
              if (tightestLabel != null && tightestLabel!.isNotEmpty)
                KpiMetric(
                  label: 'Tightest',
                  value: tightestLabel!,
                  tone: LockinTone.accent,
                ),
            ],
          ),
        ],
      ),
    );
  }
}
