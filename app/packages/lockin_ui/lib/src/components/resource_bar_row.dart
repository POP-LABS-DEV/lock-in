import 'package:flutter/material.dart';

import '../colors.dart';
import '../icon_badge.dart';
import '../lockin_card.dart';
import '../type.dart';
import '../usage_meter.dart';

/// Ranked resource consumer row showing icon, Title Case label, CPU/battery metrics,
/// proportional [UsageMeter], and optional tap drill-down.
class ResourceBarRow extends StatelessWidget {
  const ResourceBarRow({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.primaryMetric,
    this.secondaryMetric,
    required this.fraction,
    this.tone = LockinTone.accent,
    this.tag,
    this.onTap,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final String primaryMetric;
  final String? secondaryMetric;
  final double fraction;
  final LockinTone tone;
  final String? tag;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fillColor = tone == LockinTone.neutral
        ? palette.muted
        : palette.tone(tone);
    final sec = secondaryMetric;
    final metaTag = tag;

    return LockinCard(
      onTap: onTap,
      padding: const EdgeInsets.all(LockinSpace.md + 2),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              IconBadge(icon: icon, tone: tone, tinted: true, size: 38),
              const SizedBox(width: LockinSpace.md),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette)
                                .copyWith(fontSize: 15),
                          ),
                        ),
                        if (metaTag != null && metaTag.isNotEmpty) ...[
                          const SizedBox(width: LockinSpace.sm),
                          Text(
                            metaTag,
                            style: LockinType.small(palette)
                                .copyWith(color: palette.faint, fontSize: 11.5),
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 2),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette).copyWith(
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: LockinSpace.sm),
              Column(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Text(
                    primaryMetric,
                    style: LockinType.title(palette).copyWith(
                      fontSize: 15,
                      color: fillColor,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                  if (sec != null && sec.isNotEmpty)
                    Text(
                      sec,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 11.5,
                        color: palette.faint,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                ],
              ),
              if (onTap != null) ...[
                const SizedBox(width: LockinSpace.xs),
                Icon(
                  Icons.chevron_right_rounded,
                  size: 18,
                  color: palette.faint,
                ),
              ],
            ],
          ),
          const SizedBox(height: LockinSpace.md),
          UsageMeter(value: fraction, color: fillColor),
        ],
      ),
    );
  }
}
