import 'package:flutter/material.dart';

import '../colors.dart';
import '../icon_badge.dart';
import '../lockin_button.dart';
import '../lockin_card.dart';
import '../type.dart';

/// Centered empty state with icon badge, Title Case headline, body copy, and optional CTA.
class LockinEmptyState extends StatelessWidget {
  const LockinEmptyState({
    super.key,
    required this.icon,
    required this.title,
    required this.body,
    this.tone = LockinTone.accent,
    this.actionLabel,
    this.actionIcon,
    this.onAction,
  });

  final IconData icon;
  final String title;
  final String body;
  final LockinTone tone;
  final String? actionLabel;
  final IconData? actionIcon;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final cta = actionLabel;
    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 28),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          IconBadge(icon: icon, tone: tone, tinted: true, size: 52),
          const SizedBox(height: 14),
          Text(
            title,
            textAlign: TextAlign.center,
            style: LockinType.title(palette)
                .copyWith(fontSize: 17, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 6),
          Text(
            body,
            textAlign: TextAlign.center,
            style: LockinType.body(palette),
          ),
          if (cta != null && onAction != null) ...[
            const SizedBox(height: 18),
            LockinButton(
              label: cta,
              icon: actionIcon,
              kind: LockinButtonKind.secondary,
              compact: true,
              onPressed: onAction,
            ),
          ],
        ],
      ),
    );
  }
}
