import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'type.dart';

/// Rows that belong together in one card, split by hairlines.
class LockinGroup extends StatelessWidget {
  const LockinGroup({super.key, required this.children});

  final List<Widget> children;

  /// Hairlines start under the text column, past the icon when the row has one.
  static double _inset(Widget row) {
    if (row is Padding) {
      final indent = row.padding.resolve(TextDirection.ltr).left;
      return indent + _inset(row.child ?? const SizedBox());
    }
    return row is GroupRow && row.icon != null ? 62 : 16;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        children: [
          for (var i = 0; i < children.length; i++) ...[
            if (i > 0)
              Padding(
                padding: EdgeInsets.only(left: _inset(children[i])),
                child: Divider(color: palette.line, height: 1),
              ),
            children[i],
          ],
        ],
      ),
    );
  }
}

/// A row inside [LockinGroup]. [trailing] wins over [value] and [chevron].
class GroupRow extends StatelessWidget {
  const GroupRow({
    super.key,
    required this.title,
    this.icon,
    this.tone = LockinTone.accent,
    this.subtitle,
    this.value,
    this.trailing,
    this.extras = const [],
    this.chevron = false,
    this.onTap,
  });

  final String title;
  final IconData? icon;
  final LockinTone tone;
  final String? subtitle;
  final String? value;
  final Widget? trailing;
  final List<Widget> extras;
  final bool chevron;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final iconData = icon;
    final subtitleText = subtitle;
    final valueText = value;
    final end = trailing;
    return InkWell(
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 13),
        child: Row(
          children: [
            if (iconData != null) ...[
              IconBadge(icon: iconData, tone: tone, size: 34),
              const SizedBox(width: 12),
            ],
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    title,
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  if (subtitleText != null) ...[
                    const SizedBox(height: 2),
                    Text(subtitleText, style: LockinType.small(palette)),
                  ],
                  if (extras.isNotEmpty) ...[
                    const SizedBox(height: 6),
                    Wrap(spacing: 8, runSpacing: 4, children: extras),
                  ],
                ],
              ),
            ),
            if (end != null) ...[
              const SizedBox(width: 12),
              end,
            ] else ...[
              if (valueText != null) ...[
                const SizedBox(width: 12),
                ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 150),
                  child: Text(
                    valueText,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    textAlign: TextAlign.end,
                    style: LockinType.body(palette),
                  ),
                ),
              ],
              if (chevron) ...[
                const SizedBox(width: 4),
                Icon(Icons.chevron_right_rounded, color: palette.faint),
              ],
            ],
          ],
        ),
      ),
    );
  }
}
