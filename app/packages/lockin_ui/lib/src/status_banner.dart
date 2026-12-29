import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'meta_line.dart';
import 'type.dart';

class StatusStat {
  const StatusStat({
    required this.label,
    required this.value,
    this.highlight = false,
  });

  final String label;
  final String value;
  final bool highlight;
}

class StatusBanner extends StatelessWidget {
  const StatusBanner({
    super.key,
    required this.title,
    required this.stats,
    this.badge,
    this.footerIcon,
    this.footer,
    this.footerTrailing,
  });

  final String title;
  final String? badge;
  final List<StatusStat> stats;
  final IconData? footerIcon;
  final String? footer;
  final String? footerTrailing;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final footerText = footer;
    final footerIconData = footerIcon;
    return LockinCard(
      glow: palette.ok,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 18,
                height: 18,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: palette.ok.withValues(alpha: 0.18),
                  shape: BoxShape.circle,
                ),
                child: Container(
                  width: 8,
                  height: 8,
                  decoration: BoxDecoration(
                    color: palette.ok,
                    shape: BoxShape.circle,
                  ),
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  title,
                  style: LockinType.title(palette).copyWith(fontSize: 17),
                ),
              ),
              if (badge != null) LockinPill(label: badge!, tone: LockinTone.ok),
            ],
          ),
          if (stats.isNotEmpty) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                for (var i = 0; i < stats.length; i++) ...[
                  if (i > 0) const SizedBox(width: LockinSpace.sm),
                  Expanded(child: _StatCell(stat: stats[i])),
                ],
              ],
            ),
          ],
          if (footerText != null) ...[
            const SizedBox(height: LockinSpace.sm),
            DecoratedBox(
              decoration: BoxDecoration(
                color: palette.background.withValues(alpha: 0.6),
                borderRadius: BorderRadius.circular(LockinRadius.badge),
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 11,
                ),
                child: Row(
                  children: [
                    Expanded(
                      child: footerIconData != null
                          ? MetaLine(icon: footerIconData, text: footerText)
                          : Text(footerText, style: LockinType.body(palette)),
                    ),
                    if (footerTrailing != null) ...[
                      const SizedBox(width: 8),
                      Text(footerTrailing!, style: LockinType.small(palette)),
                    ],
                  ],
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _StatCell extends StatelessWidget {
  const _StatCell({required this.stat});

  final StatusStat stat;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.background.withValues(alpha: 0.6),
        borderRadius: BorderRadius.circular(LockinRadius.badge),
      ),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 12, 12, 13),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(stat.label.toUpperCase(), style: LockinType.caption(palette)),
            const SizedBox(height: 6),
            Text(
              stat.value,
              style: LockinType.title(
                palette,
              ).copyWith(color: stat.highlight ? palette.accent : palette.text),
            ),
          ],
        ),
      ),
    );
  }
}
