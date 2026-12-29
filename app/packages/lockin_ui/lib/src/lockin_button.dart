import 'package:flutter/material.dart';

import 'colors.dart';

enum LockinButtonKind { primary, secondary, quiet, danger }

class LockinButton extends StatelessWidget {
  const LockinButton({
    super.key,
    required this.label,
    this.onPressed,
    this.icon,
    this.kind = LockinButtonKind.primary,
    this.compact = false,
  });

  final String label;
  final VoidCallback? onPressed;
  final IconData? icon;
  final LockinButtonKind kind;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final iconData = icon;
    final child = iconData == null
        ? Text(label, maxLines: 1, overflow: TextOverflow.ellipsis)
        : Row(
            mainAxisAlignment: MainAxisAlignment.center,
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(iconData, size: compact ? 15 : 20),
              SizedBox(width: compact ? 5 : LockinSpace.sm),
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
          );
    final compactStyle = compact
        ? ButtonStyle(
            minimumSize: const WidgetStatePropertyAll(Size(0, 34)),
            padding: const WidgetStatePropertyAll(
              EdgeInsets.symmetric(horizontal: 13, vertical: 6),
            ),
            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
            visualDensity: VisualDensity.compact,
            shape: WidgetStatePropertyAll(
              RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(LockinRadius.pill),
              ),
            ),
            textStyle: const WidgetStatePropertyAll(
              TextStyle(
                fontFamily: 'Roboto',
                fontSize: 13,
                fontWeight: FontWeight.w600,
                letterSpacing: 0.1,
              ),
            ),
          )
        : null;
    return switch (kind) {
      LockinButtonKind.primary => FilledButton(
        onPressed: onPressed,
        style: compactStyle,
        child: child,
      ),
      LockinButtonKind.secondary => FilledButton(
        onPressed: onPressed,
        style: FilledButton.styleFrom(
          backgroundColor: palette.surfaceHigh,
          foregroundColor: palette.text,
        ).merge(compactStyle),
        child: child,
      ),
      LockinButtonKind.danger => FilledButton(
        onPressed: onPressed,
        style: FilledButton.styleFrom(
          backgroundColor: palette.danger.withValues(alpha: 0.16),
          foregroundColor: palette.danger,
          side: BorderSide(color: palette.danger.withValues(alpha: 0.35)),
        ).merge(compactStyle),
        child: child,
      ),
      LockinButtonKind.quiet => TextButton(
        onPressed: onPressed,
        style: compactStyle,
        child: child,
      ),
    };
  }
}
