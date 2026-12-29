import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';

class PermissionLine {
  const PermissionLine({
    required this.step,
    required this.icon,
    required this.title,
    required this.why,
    required this.granted,
  });

  final String step;
  final IconData icon;
  final String title;
  final String why;
  final bool granted;
}

/// One permission. An [optional] one that is off reads Off instead of Missing.
class PermissionCard extends StatelessWidget {
  const PermissionCard({
    super.key,
    required this.permission,
    this.optional = false,
    this.onTap,
  });

  final PermissionLine permission;
  final bool optional;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final granted = permission.granted;
    final alarm = !granted && !optional;
    return LockinCard(
      onTap: onTap,
      color: alarm ? palette.tint(palette.danger, 0.07) : null,
      borderColor: alarm ? palette.danger.withValues(alpha: 0.4) : null,
      padding: const EdgeInsets.fromLTRB(14, 14, 14, 16),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          IconBadge(
            icon: permission.icon,
            tone: alarm ? LockinTone.danger : LockinTone.neutral,
            tinted: alarm,
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        permission.title,
                        style: LockinType.title(palette),
                      ),
                    ),
                    const SizedBox(width: 8),
                    LockinPill(
                      label: granted
                          ? 'Granted'
                          : (optional ? 'Off' : 'Missing'),
                      tone: granted
                          ? LockinTone.ok
                          : (optional ? LockinTone.neutral : LockinTone.danger),
                    ),
                  ],
                ),
                const SizedBox(height: 4),
                Text(permission.why, style: LockinType.body(palette)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
