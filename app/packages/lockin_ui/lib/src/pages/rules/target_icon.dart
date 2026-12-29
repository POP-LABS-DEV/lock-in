import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../popular_targets.dart';

/// The app's own launcher icon, a kit icon, or the first letter of its name.
///
/// [Icons.apps_outlined] is the generic default, so it falls through to the letter.
class TargetIcon extends StatelessWidget {
  const TargetIcon({
    super.key,
    required this.name,
    this.image,
    this.icon = Icons.apps_outlined,
    this.tone,
    this.selected = false,
    this.size = 40,
  });

  final String name;
  final Uint8List? image;
  final IconData icon;
  final LockinTone? tone;
  final bool selected;
  final double size;

  static IconData iconFor(String appId) => PopularTargets.iconFor(appId);

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bytes = image;
    if (bytes != null && bytes.isNotEmpty) {
      final radius = BorderRadius.circular(size * 0.24);
      return SizedBox.square(
        dimension: size,
        child: DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: radius,
            border: Border.all(
              color: selected
                  ? palette.accent.withValues(alpha: 0.7)
                  : palette.line.withValues(alpha: 0.7),
              width: selected ? 1.25 : 0.75,
            ),
          ),
          child: ClipRRect(
            borderRadius: radius,
            child: Image.memory(
              bytes,
              width: size,
              height: size,
              fit: BoxFit.cover,
              filterQuality: FilterQuality.medium,
              gaplessPlayback: true,
              errorBuilder: (context, error, stack) => _letter(palette),
            ),
          ),
        ),
      );
    }
    if (icon != Icons.apps_outlined && size < 24) {
      final color = tone != null
          ? palette.tone(tone!)
          : (selected ? palette.accent : palette.muted);
      return Icon(icon, size: size * 0.9, color: color);
    }
    if (icon != Icons.apps_outlined) {
      final resolvedTone =
          tone ?? (selected ? LockinTone.accent : LockinTone.neutral);
      return IconBadge(
        icon: icon,
        size: size,
        tone: resolvedTone,
        tinted: selected || tone != null,
      );
    }
    return _letter(palette);
  }

  Widget _letter(LockinPalette palette) {
    final trimmed = name.trim();
    final letter = trimmed.isEmpty ? '?' : trimmed.characters.first;
    final tint = selected ? palette.accent : palette.text;
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: selected ? tint.withValues(alpha: 0.14) : palette.surfaceHigh,
        borderRadius: BorderRadius.circular(size * 0.3),
      ),
      child: Text(
        letter.toUpperCase(),
        style: TextStyle(
          color: tint.withValues(alpha: selected ? 1 : 0.85),
          fontSize: size * 0.42,
          fontWeight: FontWeight.w700,
          height: 1,
        ),
      ),
    );
  }
}
