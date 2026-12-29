import 'package:flutter/material.dart';

import 'colors.dart';

class IconBadge extends StatelessWidget {
  const IconBadge({
    super.key,
    required this.icon,
    this.tone = LockinTone.accent,
    this.tinted = false,
    this.size = 40,
  });

  final IconData icon;
  final LockinTone tone;

  /// Fill the tile with the tone instead of the neutral surface.
  final bool tinted;
  final double size;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = tone == LockinTone.neutral
        ? palette.text
        : palette.tone(tone);
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: tinted ? color.withValues(alpha: 0.14) : palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.badge),
      ),
      child: Icon(
        icon,
        size: size * 0.5,
        color: tone == LockinTone.neutral
            ? color.withValues(alpha: 0.8)
            : color,
      ),
    );
  }
}
