import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

/// A read-only status tag. Filters and removable values use [LockinChip].
class LockinPill extends StatelessWidget {
  const LockinPill({
    super.key,
    required this.label,
    this.tone = LockinTone.neutral,
    this.dot = false,
    this.icon,
  });

  final String label;
  final LockinTone tone;
  final bool dot;
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final neutral = tone == LockinTone.neutral;
    final color = palette.tone(tone);
    final iconData = icon;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: neutral ? palette.surfaceHigh : color.withValues(alpha: 0.13),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (dot) ...[
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(color: color, shape: BoxShape.circle),
              ),
              const SizedBox(width: 6),
            ] else if (iconData != null) ...[
              Icon(iconData, size: 13, color: color),
              const SizedBox(width: 5),
            ],
            Flexible(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.small(palette).copyWith(
                  color: neutral ? palette.muted : color,
                  fontWeight: FontWeight.w600,
                  fontSize: 12,
                  letterSpacing: 0.1,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
