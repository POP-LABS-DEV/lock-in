import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'type.dart';

/// The protection session at the top of the rules list. Off shows [actionLabel] as a button.
class ProtectionStrip extends StatelessWidget {
  const ProtectionStrip({
    super.key,
    required this.on,
    required this.title,
    required this.detail,
    this.badge,
    this.badgeTone = LockinTone.ok,
    this.actionLabel,
    this.onTap,
    this.onAction,
  });

  final bool on;
  final String title;
  final String detail;
  final String? badge;
  final LockinTone badgeTone;
  final String? actionLabel;
  final VoidCallback? onTap;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final mark = badge;
    final action = actionLabel;
    return LockinCard(
      onTap: onTap,
      sideBar: on ? palette.ok : null,
      glow: on ? palette.ok : null,
      borderColor: on ? palette.ok.withValues(alpha: 0.24) : null,
      padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
      child: Row(
        children: [
          IconBadge(
            icon: on ? Icons.verified_user_outlined : Icons.shield_outlined,
            tone: on ? LockinTone.ok : LockinTone.neutral,
            tinted: on,
            size: 38,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(
                          palette,
                        ).copyWith(fontSize: 15.5, fontWeight: FontWeight.w700),
                      ),
                    ),
                    if (mark != null) ...[
                      const SizedBox(width: 8),
                      LockinPill(label: mark, tone: badgeTone, dot: true),
                    ],
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  detail,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette).copyWith(fontSize: 12),
                ),
              ],
            ),
          ),
          if (action != null) ...[
            const SizedBox(width: 10),
            FilledButton(
              onPressed: onAction,
              style: FilledButton.styleFrom(
                minimumSize: const Size(0, 36),
                padding: const EdgeInsets.symmetric(horizontal: 14),
              ),
              child: Text(action),
            ),
          ] else
            Padding(
              padding: const EdgeInsets.only(left: 6),
              child: Icon(
                Icons.chevron_right_rounded,
                size: 18,
                color: on ? palette.ok : palette.faint,
              ),
            ),
        ],
      ),
    );
  }
}
