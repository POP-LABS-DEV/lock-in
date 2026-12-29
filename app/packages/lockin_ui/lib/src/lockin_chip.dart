import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class LockinChip extends StatelessWidget {
  const LockinChip({
    super.key,
    required this.label,
    this.selected = false,
    this.onTap,
    this.onRemove,
    this.icon,
    this.leading,
    this.dense = false,
    this.comfortable = false,
    this.fullWidth = false,
  });

  final String label;
  final bool selected;
  final VoidCallback? onTap;
  final VoidCallback? onRemove;
  final IconData? icon;

  /// Drawn before the label instead of [icon], for an app's own launcher icon.
  final Widget? leading;
  final bool dense;

  /// Larger 44px minimum tap target with stronger selected/unselected contrast.
  final bool comfortable;
  final bool fullWidth;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isDense = dense && !comfortable;
    final foreground = selected
        ? palette.onAccent
        : (comfortable ? palette.text : palette.muted);
    final background = selected
        ? palette.accent
        : (comfortable
              ? palette.surfaceHigh.withValues(alpha: 0.72)
              : palette.surface);
    final border = comfortable
        ? BorderSide(
            color: selected
                ? palette.accent
                : palette.text.withValues(alpha: 0.22),
            width: 1.5,
          )
        : (selected ? BorderSide.none : BorderSide(color: palette.line));
    final remove = onRemove;
    Widget content = Padding(
      padding: EdgeInsets.symmetric(
        horizontal: comfortable ? 16 : (isDense ? 10 : 16),
        vertical: comfortable ? 10 : (isDense ? 4 : 8),
      ),
      child: Row(
        mainAxisSize: fullWidth ? MainAxisSize.max : MainAxisSize.min,
        children: [
          if (leading != null) ...[
            leading!,
            const SizedBox(width: 6),
          ] else if (icon != null) ...[
            Icon(
              icon,
              size: comfortable ? 18 : (isDense ? 12 : 16),
              color: foreground,
            ),
            SizedBox(width: comfortable ? 8 : 6),
          ],
          if (fullWidth)
            Expanded(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.body(palette).copyWith(
                  color: selected ? foreground : palette.text,
                  fontSize: comfortable ? 14.5 : (isDense ? 12 : 14),
                  fontWeight: comfortable && selected
                      ? FontWeight.w700
                      : FontWeight.w600,
                ),
              ),
            )
          else
            ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: MediaQuery.sizeOf(context).width * 0.45,
              ),
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.body(palette).copyWith(
                  color: selected ? foreground : palette.text,
                  fontSize: comfortable ? 14.5 : (isDense ? 12 : 14),
                  fontWeight: comfortable && selected
                      ? FontWeight.w700
                      : FontWeight.w600,
                ),
              ),
            ),
          if (remove != null) ...[
            const SizedBox(width: 6),
            GestureDetector(
              onTap: remove,
              child: Icon(Icons.close_rounded, size: 15, color: foreground),
            ),
          ],
        ],
      ),
    );
    if (comfortable) {
      content = ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 44),
        child: content,
      );
    }
    return Material(
      color: background,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: border,
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(onTap: onTap, child: content),
    );
  }
}
