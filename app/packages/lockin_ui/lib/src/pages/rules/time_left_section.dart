import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'target_icon.dart';

/// Live remaining time or opens budget for an enabled quota rule.
class ActiveQuotaRow {
  const ActiveQuotaRow({
    required this.flowId,
    required this.targetKey,
    required this.title,
    required this.ruleTitle,
    required this.remainingLabel,
    required this.usedOfLimitLabel,
    required this.resetLabel,
    required this.fractionRemaining,
    this.countsMedia = false,
    this.windowLabel = 'Daily',
    this.icon = Icons.apps_outlined,
    this.tone,
    this.image,
  });

  final String flowId;
  final String targetKey;
  final String title;
  final String ruleTitle;
  final String remainingLabel;
  final String usedOfLimitLabel;
  final String resetLabel;
  final double fractionRemaining;
  final bool countsMedia;
  final String windowLabel;
  final IconData icon;
  final LockinTone? tone;
  final Uint8List? image;

  bool get isExhausted => fractionRemaining <= 0;
  bool get isLow => !isExhausted && fractionRemaining <= 0.25;
}

/// Review-style card displaying remaining allowances across enabled quota rules.
class TimeLeftSection extends StatelessWidget {
  const TimeLeftSection({super.key, required this.quotas, this.onOpenRule});

  final List<ActiveQuotaRow> quotas;
  final ValueChanged<String>? onOpenRule;

  @override
  Widget build(BuildContext context) {
    if (quotas.isEmpty) return const SizedBox.shrink();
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
                    'Time left on apps',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                ),
                LockinPill(
                  label:
                      '${quotas.length} ${quotas.length == 1 ? 'limit' : 'limits'}',
                  tone: LockinTone.accent,
                ),
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var i = 0; i < quotas.length; i++) ...[
            if (i > 0)
              Divider(
                height: 1,
                indent: 64,
                endIndent: 14,
                color: palette.line.withValues(alpha: 0.7),
              ),
            _QuotaRow(
              row: quotas[i],
              onTap: onOpenRule == null
                  ? null
                  : () => onOpenRule!(quotas[i].flowId),
            ),
          ],
        ],
      ),
    );
  }
}

class _QuotaRow extends StatelessWidget {
  const _QuotaRow({required this.row, this.onTap});

  final ActiveQuotaRow row;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fraction = row.fractionRemaining.clamp(0.0, 1.0);
    final tone = row.isExhausted || fraction <= 0.15
        ? LockinTone.danger
        : fraction <= 0.35
        ? LockinTone.accent
        : LockinTone.ok;
    final barColor = palette.tone(tone);
    final pct = (fraction * 100).round();
    final sameRuleName =
        row.ruleTitle.trim().isEmpty ||
        row.ruleTitle.trim().toLowerCase() == row.title.trim().toLowerCase();
    final subParts = <String>[
      if (!sameRuleName) row.ruleTitle.trim(),
      row.usedOfLimitLabel,
      row.resetLabel,
    ];
    return InkWell(
      key: Key('active-quota-${row.flowId}-${row.targetKey}'),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.center,
          children: [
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
                      Text(
                        row.remainingLabel,
                        style: LockinType.title(palette).copyWith(
                          fontSize: 14,
                          fontWeight: FontWeight.w700,
                          color: barColor,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 2),
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          subParts.join(' · '),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.small(palette)
                              .copyWith(fontSize: 11.5, color: palette.faint),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        '$pct%',
                        style: LockinType.small(palette).copyWith(
                          fontSize: 11,
                          color: palette.faint,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ],
                  ),
                  if (row.countsMedia) ...[
                    const SizedBox(height: 4),
                    Row(
                      children: [
                        Icon(
                          Icons.headphones_rounded,
                          size: 12,
                          color: palette.accent,
                        ),
                        const SizedBox(width: 4),
                        Text(
                          'Counts background audio',
                          style: LockinType.small(palette).copyWith(
                            fontSize: 11,
                            color: palette.accent,
                            fontWeight: FontWeight.w500,
                          ),
                        ),
                      ],
                    ),
                  ],
                  const SizedBox(height: 6),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    child: SizedBox(
                      height: 4.5,
                      child: ColoredBox(
                        color: palette.surfaceHigh,
                        child: Align(
                          alignment: Alignment.centerLeft,
                          child: FractionallySizedBox(
                            widthFactor: fraction.clamp(0.02, 1.0),
                            heightFactor: 1,
                            child: DecoratedBox(
                              decoration: BoxDecoration(
                                gradient: LinearGradient(
                                  colors: [
                                    barColor.withValues(alpha: 0.65),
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
