import 'package:flutter/material.dart';

import '../colors.dart';
import '../lockin_card.dart';
import '../lockin_pill.dart';
import '../type.dart';

class HeroStat {
  const HeroStat({
    required this.label,
    required this.value,
    this.tone = LockinTone.neutral,
  });

  final String label;
  final String value;
  final LockinTone tone;
}

/// Top summary hero card displaying a primary tabular numeral, semantic status pill,
/// supporting KPI strip, and optional tappable footer action.
class MetricHeroCard extends StatelessWidget {
  const MetricHeroCard({
    super.key,
    required this.eyebrow,
    required this.primaryValue,
    this.secondaryValue,
    this.badge,
    this.tone = LockinTone.ok,
    this.stats = const [],
    this.footerIcon,
    this.footerLabel,
    this.footerTrailing,
    this.onFooterTap,
  });

  final String eyebrow;
  final String primaryValue;
  final String? secondaryValue;
  final String? badge;
  final LockinTone tone;
  final List<HeroStat> stats;
  final IconData? footerIcon;
  final String? footerLabel;
  final String? footerTrailing;
  final VoidCallback? onFooterTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final accentColor = palette.tone(tone);
    final secondary = secondaryValue;
    final pill = badge;
    final footer = footerLabel;

    return LockinCard(
      glow: accentColor,
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(
              LockinSpace.lg,
              LockinSpace.lg,
              LockinSpace.lg,
              LockinSpace.md,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        eyebrow.toUpperCase(),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.caption(palette),
                      ),
                    ),
                    if (pill != null && pill.isNotEmpty)
                      LockinPill(label: pill, tone: tone, dot: true),
                  ],
                ),
                const SizedBox(height: LockinSpace.sm),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.baseline,
                  textBaseline: TextBaseline.alphabetic,
                  children: [
                    Text(
                      primaryValue,
                      style: LockinType.numeral(palette)
                          .copyWith(fontSize: 34, fontWeight: FontWeight.w700),
                    ),
                    if (secondary != null && secondary.isNotEmpty) ...[
                      const SizedBox(width: LockinSpace.sm),
                      Expanded(
                        child: Text(
                          secondary,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.body(palette).copyWith(
                            color: palette.muted,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
                if (stats.isNotEmpty) ...[
                  const SizedBox(height: LockinSpace.lg),
                  Row(
                    children: [
                      for (var i = 0; i < stats.length; i++) ...[
                        if (i > 0)
                          Container(
                            width: 1,
                            height: 28,
                            margin: const EdgeInsets.symmetric(
                              horizontal: LockinSpace.md,
                            ),
                            color: palette.line,
                          ),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                stats[i].label,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: LockinType.small(palette).copyWith(
                                  fontSize: 11.5,
                                  color: palette.faint,
                                ),
                              ),
                              const SizedBox(height: 3),
                              Text(
                                stats[i].value,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: LockinType.title(palette).copyWith(
                                  fontSize: 14.5,
                                  color: stats[i].tone == LockinTone.neutral
                                      ? palette.text
                                      : palette.tone(stats[i].tone),
                                  fontFeatures: const [
                                    FontFeature.tabularFigures(),
                                  ],
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ],
                  ),
                ],
              ],
            ),
          ),
          if (footer != null && footer.isNotEmpty)
            Material(
              color: palette.tint(palette.accent, 0.08),
              child: InkWell(
                onTap: onFooterTap,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: palette.line)),
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: LockinSpace.lg,
                      vertical: LockinSpace.md,
                    ),
                    child: Row(
                      children: [
                        if (footerIcon != null) ...[
                          Icon(footerIcon, size: 18, color: palette.accent),
                          const SizedBox(width: LockinSpace.sm),
                        ],
                        Expanded(
                          child: Text(
                            footer,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.small(palette).copyWith(
                              color: palette.text,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                        if (footerTrailing != null &&
                            footerTrailing!.isNotEmpty) ...[
                          const SizedBox(width: LockinSpace.sm),
                          Text(
                            footerTrailing!,
                            style: LockinType.small(palette).copyWith(
                              color: palette.accent,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ],
                        if (onFooterTap != null) ...[
                          const SizedBox(width: LockinSpace.xs),
                          Icon(
                            Icons.chevron_right_rounded,
                            size: 18,
                            color: palette.accent,
                          ),
                        ],
                      ],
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
