import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../type.dart';

/// A compact, reusable selectable row for rule targets and installed packs.
class RuleTargetTile extends StatelessWidget {
  const RuleTargetTile({
    super.key,
    required this.title,
    this.subtitle,
    this.icon,
    this.selected = false,
    this.framed = true,
    this.onTap,
    this.onRemove,
    this.trailing,
  });

  final String title;
  final String? subtitle;
  final Widget? icon;
  final bool selected;

  /// When false, renders a borderless row meant to live inside a shared
  /// hairline-divided container without double-bordered card nesting.
  final bool framed;
  final VoidCallback? onTap;
  final VoidCallback? onRemove;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final row = Row(
      children: [
        if (icon != null) ...[icon!, const SizedBox(width: 10)],
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                title,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.title(palette).copyWith(
                  fontSize: framed ? 14.5 : 14,
                  fontWeight: FontWeight.w600,
                ),
              ),
              if (subtitle != null && subtitle!.isNotEmpty) ...[
                const SizedBox(height: 1),
                Text(
                  subtitle!,
                  maxLines: framed ? 2 : 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette)
                      .copyWith(fontSize: framed ? 12.5 : 11.5),
                ),
              ],
            ],
          ),
        ),
        if (trailing != null) ...[
          const SizedBox(width: 8),
          trailing!,
        ] else if (onRemove != null)
          IconButton(
            tooltip: 'Remove',
            onPressed: onRemove,
            icon: const Icon(Icons.close_rounded, size: 17),
            color: palette.faint,
            padding: EdgeInsets.zero,
            constraints: const BoxConstraints(minWidth: 32, minHeight: 32),
            visualDensity: VisualDensity.compact,
          )
        else
          _SelectionMark(selected: selected, palette: palette),
      ],
    );

    if (!framed) {
      return InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 44),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 6),
            child: row,
          ),
        ),
      );
    }

    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      selected: selected,
      onTap: onTap,
      child: row,
    );
  }
}

class _SelectionMark extends StatelessWidget {
  const _SelectionMark({required this.selected, required this.palette});

  final bool selected;
  final LockinPalette palette;

  @override
  Widget build(BuildContext context) {
    return AnimatedContainer(
      duration: const Duration(milliseconds: 150),
      width: 22,
      height: 22,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: selected ? palette.accent : palette.surfaceHigh,
        shape: BoxShape.circle,
        border: Border.all(
          color: selected ? palette.accent : palette.line,
          width: selected ? 0 : 1,
        ),
      ),
      child: selected
          ? Icon(Icons.check_rounded, size: 15, color: palette.onAccent)
          : null,
    );
  }
}
