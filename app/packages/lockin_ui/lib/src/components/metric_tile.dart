import 'package:flutter/material.dart';

import '../colors.dart';
import '../lockin_pill.dart';
import '../type.dart';

/// Compact metric display with tabular numeral, label, and optional status pill.
class MetricTile extends StatelessWidget {
  const MetricTile({
    super.key,
    required this.label,
    required this.value,
    this.caption,
    this.badge,
    this.tone = LockinTone.neutral,
    this.boxed = true,
  });

  final String label;
  final String value;
  final String? caption;
  final String? badge;
  final LockinTone tone;
  final bool boxed;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final valueColor = tone == LockinTone.neutral
        ? palette.text
        : palette.tone(tone);
    final cap = caption;
    final pill = badge;

    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.small(palette),
              ),
            ),
            if (pill != null && pill.isNotEmpty) ...[
              const SizedBox(width: LockinSpace.xs),
              LockinPill(label: pill, tone: tone),
            ],
          ],
        ),
        const SizedBox(height: LockinSpace.xs),
        Text(
          value,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: LockinType.numeral(palette)
              .copyWith(fontSize: boxed ? 20 : 17, color: valueColor),
        ),
        if (cap != null && cap.isNotEmpty) ...[
          const SizedBox(height: 2),
          Text(
            cap,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.small(palette)
                .copyWith(color: palette.faint, fontSize: 11.5),
          ),
        ],
      ],
    );

    if (!boxed) return content;

    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surfaceHigh.withValues(alpha: 0.55),
        borderRadius: BorderRadius.circular(LockinRadius.control),
        border: Border.all(color: palette.line),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: LockinSpace.md,
          vertical: LockinSpace.md,
        ),
        child: content,
      ),
    );
  }
}
