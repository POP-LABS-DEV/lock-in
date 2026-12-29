import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'lockin_checkbox.dart';
import 'lockin_pill.dart';
import 'type.dart';

class AppRow extends StatelessWidget {
  const AppRow({
    super.key,
    required this.icon,
    required this.title,
    this.subtitle,
    this.trailing,
    this.checked,
    this.onTap,
    this.leading,
  });

  final IconData icon;

  /// Replaces the icon badge, for an app's own launcher icon.
  final Widget? leading;
  final String title;
  final String? subtitle;
  final String? trailing;

  /// Shows a checkbox at the end and tints the row when true.
  final bool? checked;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final subtitleText = subtitle;
    final trailingLabel = trailing;
    final check = checked;
    return LockinCard(
      onTap: onTap,
      selected: check ?? false,
      padding: const EdgeInsets.all(14),
      child: Row(
        children: [
          leading ??
              IconBadge(
                icon: icon,
                tone: check ?? false ? LockinTone.accent : LockinTone.neutral,
                tinted: check ?? false,
              ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: LockinType.title(palette)),
                if (subtitleText != null) ...[
                  const SizedBox(height: 2),
                  Text(subtitleText, style: LockinType.body(palette)),
                ],
              ],
            ),
          ),
          if (trailingLabel != null) ...[
            const SizedBox(width: 8),
            ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 120),
              child: LockinPill(label: trailingLabel),
            ),
          ],
          if (check != null) ...[
            const SizedBox(width: 12),
            LockinCheckbox(checked: check),
          ],
        ],
      ),
    );
  }
}
