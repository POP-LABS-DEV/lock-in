import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../type.dart';

/// Key-value parameter readout row inside Block Inspector detection views.
class InspectorParamRow extends StatelessWidget {
  const InspectorParamRow({
    super.key,
    required this.label,
    required this.value,
  });

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        Expanded(child: Text(label, style: LockinType.body(palette))),
        Text(value, style: LockinType.title(palette).copyWith(fontSize: 14.5)),
      ],
    );
  }
}

/// Removable target chip inside the Block Inspector.
class InspectorRemovableChip extends StatelessWidget {
  const InspectorRemovableChip({
    super.key,
    required this.label,
    required this.onRemove,
  });

  final String label;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.fromLTRB(13, 8, 8, 8),
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 13.5,
              fontWeight: FontWeight.w600,
              color: palette.text,
            ),
          ),
          const SizedBox(width: 6),
          GestureDetector(
            onTap: onRemove,
            child: Icon(Icons.close_rounded, size: 15, color: palette.faint),
          ),
        ],
      ),
    );
  }
}

/// Accent-tinted `+ Add Target` chip inside the Block Inspector.
class InspectorAddChip extends StatelessWidget {
  const InspectorAddChip({super.key, required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.accent.withValues(alpha: 0.14),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: palette.accent.withValues(alpha: 0.45)),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 13, vertical: 8),
          child: Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 13.5,
              fontWeight: FontWeight.w600,
              color: palette.accent,
            ),
          ),
        ),
      ),
    );
  }
}

/// Action tile inside the 2x3 Punishment action grid.
class InspectorActionTile extends StatelessWidget {
  const InspectorActionTile({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
    this.showLock = false,
  });

  final String label;
  final bool selected;
  final bool showLock;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: selected
          ? palette.danger.withValues(alpha: 0.16)
          : palette.background.withValues(alpha: 0.72),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: BorderSide(
          color: selected
              ? palette.danger.withValues(alpha: 0.62)
              : palette.line,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Center(
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette).copyWith(
                    fontSize: 13,
                    fontWeight: FontWeight.w600,
                    color: selected ? palette.danger : palette.text,
                  ),
                ),
              ),
              if (showLock) ...[
                const SizedBox(width: 5),
                Icon(Icons.lock_outline_rounded, size: 13, color: palette.ok),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// Selectable duration or logic pill inside the Block Inspector.
class InspectorSelectablePill extends StatelessWidget {
  const InspectorSelectablePill({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: selected
          ? palette.accent
          : palette.background.withValues(alpha: 0.72),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: selected ? palette.accent : palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
          child: Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 13.5,
              fontWeight: FontWeight.w600,
              color: selected ? palette.onAccent : palette.muted,
            ),
          ),
        ),
      ),
    );
  }
}
