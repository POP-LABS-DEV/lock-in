import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'lockin_switch.dart';
import 'type.dart';

class SettingsRow extends StatelessWidget {
  const SettingsRow({
    super.key,
    required this.icon,
    required this.title,
    this.subtitle,
    this.badge,
    this.chevron = false,
    this.switchValue,
    this.onSwitch,
    this.onTap,
    this.trailing,
  });

  final IconData icon;
  final String title;
  final String? subtitle;
  final String? badge;
  final bool chevron;
  final bool? switchValue;
  final ValueChanged<bool>? onSwitch;
  final VoidCallback? onTap;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final subtitleText = subtitle;
    final badgeText = badge;
    final enabled = switchValue;
    return LockinCard(
      onTap: onTap,
      padding: const EdgeInsets.fromLTRB(14, 14, 14, 14),
      child: Row(
        children: [
          IconBadge(icon: icon),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(title, style: LockinType.title(palette)),
                    ),
                    if (badgeText != null) ...[
                      const SizedBox(width: 8),
                      LockinPill(label: badgeText, tone: LockinTone.accent),
                    ],
                  ],
                ),
                if (subtitleText != null) ...[
                  const SizedBox(height: 2),
                  Text(subtitleText, style: LockinType.body(palette)),
                ],
              ],
            ),
          ),
          if (enabled != null) ...[
            const SizedBox(width: 12),
            LockinSwitch(value: enabled, onChanged: onSwitch),
          ] else if (chevron) ...[
            const SizedBox(width: 8),
            Icon(Icons.chevron_right_rounded, color: palette.faint),
          ],
          if (trailing != null) ...[const SizedBox(width: 12), trailing!],
        ],
      ),
    );
  }
}
