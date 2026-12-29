import 'package:flutter/material.dart';

import '../colors.dart';
import '../type.dart';

/// One option inside [LockinSegmentedBar].
class SegmentTab {
  const SegmentTab({
    required this.id,
    required this.label,
    this.count,
    this.icon,
    this.key,
  });

  final String id;
  final String label;
  final int? count;
  final IconData? icon;
  final Key? key;
}

/// Pill-shaped segmented toggle bar with optional live count badges.
class LockinSegmentedBar extends StatelessWidget {
  const LockinSegmentedBar({
    super.key,
    required this.tabs,
    required this.selectedId,
    this.onSelected,
  });

  final List<SegmentTab> tabs;
  final String selectedId;
  final ValueChanged<String>? onSelected;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          for (var i = 0; i < tabs.length; i++) ...[
            if (i > 0) const SizedBox(width: 4),
            Expanded(
              child: _SegmentPill(
                key: tabs[i].key,
                tab: tabs[i],
                selected: tabs[i].id == selectedId,
                onTap: onSelected == null
                    ? null
                    : () => onSelected!(tabs[i].id),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _SegmentPill extends StatelessWidget {
  const _SegmentPill({
    super.key,
    required this.tab,
    required this.selected,
    this.onTap,
  });

  final SegmentTab tab;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final foreground = selected ? palette.onAccent : palette.muted;
    final count = tab.count;
    final iconData = tab.icon;
    return Material(
      color: selected ? palette.accent : Colors.transparent,
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              if (iconData != null) ...[
                Icon(iconData, size: 16, color: foreground),
                const SizedBox(width: 6),
              ],
              Flexible(
                child: Text(
                  tab.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.body(palette).copyWith(
                    color: foreground,
                    fontWeight: FontWeight.w600,
                    height: 1.2,
                  ),
                ),
              ),
              if (count != null) ...[
                const SizedBox(width: 6),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 7,
                    vertical: 1.5,
                  ),
                  decoration: BoxDecoration(
                    color: selected
                        ? palette.onAccent.withValues(alpha: 0.16)
                        : palette.surfaceHigh,
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                  ),
                  child: Text(
                    '$count',
                    style: LockinType.small(palette).copyWith(
                      fontSize: 11.5,
                      fontWeight: FontWeight.w700,
                      color: selected ? palette.onAccent : palette.muted,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
