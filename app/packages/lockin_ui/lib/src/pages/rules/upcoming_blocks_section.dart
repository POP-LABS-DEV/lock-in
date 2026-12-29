import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'target_icon.dart';

/// Scheduled rule or Night Contract window that begins within the next 12 hours.
class UpcomingBlockRow {
  const UpcomingBlockRow({
    required this.flowId,
    required this.targetKey,
    required this.title,
    required this.ruleTitle,
    required this.startsAtUnixMs,
    required this.endsAtUnixMs,
    required this.startsInLabel,
    required this.windowLabel,
    this.isNight = false,
    this.icon = Icons.schedule_rounded,
    this.tone,
    this.image,
    this.approachProgress = 0.5,
  });

  final String flowId;
  final String targetKey;
  final String title;
  final String ruleTitle;
  final int startsAtUnixMs;
  final int endsAtUnixMs;
  final String startsInLabel;
  final String windowLabel;
  final bool isNight;
  final IconData icon;
  final LockinTone? tone;
  final Uint8List? image;

  /// Proximity of [startsAtUnixMs] within the 12-hour horizon (`0.0` far, `1.0` imminent).
  final double approachProgress;
}

/// Review-style card showing scheduled blocks and Night Contract windows starting soon.
class UpcomingBlocksSection extends StatelessWidget {
  const UpcomingBlocksSection({
    super.key,
    required this.upcoming,
    this.onOpenUpcoming,
  });

  final List<UpcomingBlockRow> upcoming;
  final ValueChanged<UpcomingBlockRow>? onOpenUpcoming;

  @override
  Widget build(BuildContext context) {
    if (upcoming.isEmpty) return const SizedBox.shrink();
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    'Coming up',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                ),
                const LockinPill(label: 'Next 12h', tone: LockinTone.info),
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var i = 0; i < upcoming.length; i++) ...[
            if (i > 0)
              Divider(
                height: 1,
                indent: 64,
                endIndent: 14,
                color: palette.line.withValues(alpha: 0.7),
              ),
            _UpcomingRow(
              row: upcoming[i],
              onTap: onOpenUpcoming == null
                  ? null
                  : () => onOpenUpcoming!(upcoming[i]),
            ),
          ],
        ],
      ),
    );
  }
}

class _UpcomingRow extends StatelessWidget {
  const _UpcomingRow({required this.row, this.onTap});

  final UpcomingBlockRow row;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final sameTitle =
        row.ruleTitle.trim().isEmpty ||
        row.ruleTitle.trim().toLowerCase() == row.title.trim().toLowerCase();
    final subtitle = sameTitle
        ? row.windowLabel
        : '${row.ruleTitle.trim()} · ${row.windowLabel}';
    final tone = row.isNight
        ? LockinTone.info
        : (row.approachProgress >= 0.75 ? LockinTone.accent : LockinTone.info);
    final barColor = palette.tone(tone);

    return InkWell(
      key: Key('active-upcoming-${row.flowId}'),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
        child: Row(
          children: [
            if (row.isNight)
              const IconBadge(
                icon: Icons.nightlight_outlined,
                tone: LockinTone.info,
                tinted: true,
                size: 38,
              )
            else
              TargetIcon(
                name: row.title,
                image: row.image,
                icon: row.icon,
                tone: row.tone,
                size: 38,
              ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          row.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 14.5),
                        ),
                      ),
                      const SizedBox(width: 8),
                      LockinPill(label: row.startsInLabel, tone: tone),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Text(
                    subtitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette)
                        .copyWith(fontSize: 11.5, color: palette.faint),
                  ),
                  const SizedBox(height: 6),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    child: SizedBox(
                      height: 4,
                      child: ColoredBox(
                        color: palette.surfaceHigh,
                        child: Align(
                          alignment: Alignment.centerLeft,
                          child: FractionallySizedBox(
                            widthFactor: row.approachProgress.clamp(0.06, 1.0),
                            heightFactor: 1,
                            child: DecoratedBox(
                              decoration: BoxDecoration(
                                gradient: LinearGradient(
                                  colors: [
                                    barColor.withValues(alpha: 0.55),
                                    barColor,
                                  ],
                                ),
                                borderRadius: BorderRadius.circular(
                                  LockinRadius.pill,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
            if (onTap != null) ...[
              const SizedBox(width: 6),
              Icon(Icons.chevron_right_rounded, size: 18, color: palette.faint),
            ],
          ],
        ),
      ),
    );
  }
}
