import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'type.dart';

/// What the user sees when a rule blocks something: what, why, and when it ends.
class BlockCard extends StatelessWidget {
  const BlockCard({
    super.key,
    required this.title,
    required this.explanation,
    this.until,
  });

  final String title;
  final String explanation;
  final String? until;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final ends = until;
    return LockinCard(
      glow: palette.accent,
      padding: const EdgeInsets.fromLTRB(24, 28, 24, 24),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Container(
            width: 84,
            height: 84,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: palette.accent.withValues(alpha: 0.07),
              shape: BoxShape.circle,
            ),
            child: Container(
              width: 58,
              height: 58,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: palette.accent.withValues(alpha: 0.15),
                shape: BoxShape.circle,
              ),
              child: Icon(
                Icons.lock_outline_rounded,
                size: 26,
                color: palette.accent,
              ),
            ),
          ),
          const SizedBox(height: LockinSpace.xl),
          Text(
            title,
            textAlign: TextAlign.center,
            style: LockinType.hero(palette),
          ),
          const SizedBox(height: LockinSpace.sm),
          Text(
            explanation,
            textAlign: TextAlign.center,
            style: LockinType.body(palette),
          ),
          if (ends != null) ...[
            const SizedBox(height: 18),
            LockinPill(
              label: 'Ends $ends',
              tone: LockinTone.accent,
              icon: Icons.schedule_rounded,
            ),
          ],
        ],
      ),
    );
  }
}
