import 'package:flutter/material.dart';

import 'colors.dart';

class LockinCard extends StatelessWidget {
  const LockinCard({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.all(LockinSpace.lg),
    this.onTap,
    this.selected = false,
    this.color,
    this.borderColor,
    this.sideBar,
    this.glow,
  });

  final Widget child;
  final EdgeInsets padding;
  final VoidCallback? onTap;
  final bool selected;
  final Color? color;
  final Color? borderColor;

  /// A 4px stripe down the left edge, clipped by the card corners.
  final Color? sideBar;

  /// A soft light from the top edge, for hero cards.
  final Color? glow;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bar = sideBar;
    final light = glow;
    Widget content = Padding(padding: padding, child: child);
    if (bar != null) {
      content = Stack(
        children: [
          content,
          Positioned(
            left: 4,
            top: 12,
            bottom: 12,
            child: Container(
              width: 3,
              decoration: BoxDecoration(
                color: bar,
                borderRadius: BorderRadius.circular(LockinRadius.pill),
              ),
            ),
          ),
        ],
      );
    }
    if (light != null) {
      content = Ink(
        decoration: BoxDecoration(
          gradient: RadialGradient(
            center: Alignment.topCenter,
            radius: 1.1,
            colors: [light.withValues(alpha: 0.10), light.withValues(alpha: 0)],
          ),
        ),
        child: content,
      );
    }
    return Material(
      color:
          color ??
          (selected ? palette.tint(palette.accent, 0.07) : palette.surface),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.card),
        side: BorderSide(
          color:
              borderColor ??
              (selected ? palette.accent.withValues(alpha: 0.7) : palette.line),
          width: selected ? 1.5 : 1,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(onTap: onTap, child: content),
    );
  }
}
