import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'type.dart';

class ChoiceTile extends StatelessWidget {
  const ChoiceTile({
    super.key,
    required this.icon,
    required this.title,
    required this.subtitle,
    this.selected = false,
    this.compact = false,
    this.onTap,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final bool selected;

  /// Compact ~84px layout suited for balanced 3-up horizontal rows.
  final bool compact;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (compact) {
      return LockinCard(
        onTap: onTap,
        selected: selected,
        padding: const EdgeInsets.fromLTRB(9, 9, 9, 9),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  width: 24,
                  height: 24,
                  decoration: BoxDecoration(
                    color: selected
                        ? palette.tint(palette.accent, 0.2)
                        : palette.surfaceHigh,
                    borderRadius: BorderRadius.circular(7),
                  ),
                  alignment: Alignment.center,
                  child: Icon(
                    icon,
                    size: 14,
                    color: selected ? palette.accent : palette.muted,
                  ),
                ),
                const Spacer(),
                _Radio(selected: selected, palette: palette, size: 16),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              title,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.title(palette).copyWith(
                fontSize: 12.5,
                fontWeight: FontWeight.w700,
                height: 1.18,
              ),
            ),
            const SizedBox(height: 2),
            Text(
              subtitle,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette)
                  .copyWith(fontSize: 11, height: 1.2),
            ),
          ],
        ),
      );
    }

    return LockinCard(
      onTap: onTap,
      selected: selected,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              IconBadge(
                icon: icon,
                tone: selected ? LockinTone.accent : LockinTone.neutral,
                tinted: selected,
              ),
              const Spacer(),
              _Radio(selected: selected, palette: palette),
            ],
          ),
          const SizedBox(height: 14),
          Text(title, style: LockinType.title(palette)),
          const SizedBox(height: 4),
          Text(subtitle, style: LockinType.body(palette)),
        ],
      ),
    );
  }
}

class _Radio extends StatelessWidget {
  const _Radio({required this.selected, required this.palette, this.size = 20});

  final bool selected;
  final LockinPalette palette;
  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: selected ? palette.accent : null,
        border: selected ? null : Border.all(color: palette.faint, width: 1.5),
      ),
      child: selected
          ? Icon(Icons.check_rounded, size: size * 0.7, color: palette.onAccent)
          : null,
    );
  }
}
