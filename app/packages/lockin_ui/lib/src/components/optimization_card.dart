import 'package:flutter/material.dart';

import '../colors.dart';
import '../icon_badge.dart';
import '../lockin_button.dart';
import '../lockin_card.dart';
import '../lockin_pill.dart';
import '../lockin_switch.dart';
import '../type.dart';

enum OptimizationCardKind { safeToggle, systemAction, policyLink }

/// Actionable power optimization card supporting one-tap safe switches,
/// Android system settings actions, and policy editor deep links.
class OptimizationCard extends StatelessWidget {
  const OptimizationCard({
    super.key,
    required this.icon,
    required this.title,
    required this.summary,
    required this.impactLabel,
    required this.kind,
    this.applied = false,
    this.protectionOn = false,
    this.actionLabel,
    this.onToggle,
    this.onTap,
  });

  final IconData icon;
  final String title;
  final String summary;
  final String impactLabel;
  final OptimizationCardKind kind;
  final bool applied;
  final bool protectionOn;
  final String? actionLabel;
  final ValueChanged<bool>? onToggle;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = applied
        ? LockinTone.ok
        : switch (kind) {
            OptimizationCardKind.safeToggle => LockinTone.accent,
            OptimizationCardKind.systemAction => LockinTone.danger,
            OptimizationCardKind.policyLink => LockinTone.info,
          };

    final canTapCard = switch (kind) {
      OptimizationCardKind.safeToggle => onToggle != null,
      OptimizationCardKind.systemAction => onTap != null,
      OptimizationCardKind.policyLink => onTap != null,
    };

    void handleCardTap() {
      if (kind == OptimizationCardKind.safeToggle) {
        onToggle?.call(!applied);
      } else {
        onTap?.call();
      }
    }

    return LockinCard(
      onTap: canTapCard ? handleCardTap : null,
      sideBar: applied ? palette.ok : null,
      padding: const EdgeInsets.all(LockinSpace.lg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              IconBadge(icon: icon, tone: tone, tinted: true, size: 40),
              const SizedBox(width: LockinSpace.md),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      style: LockinType.title(palette).copyWith(fontSize: 15.5),
                    ),
                    const SizedBox(height: 4),
                    Text(summary, style: LockinType.body(palette)),
                  ],
                ),
              ),
              if (kind == OptimizationCardKind.safeToggle) ...[
                const SizedBox(width: LockinSpace.sm),
                LockinSwitch(value: applied, onChanged: onToggle),
              ] else if (kind == OptimizationCardKind.policyLink) ...[
                const SizedBox(width: LockinSpace.xs),
                Icon(
                  Icons.chevron_right_rounded,
                  size: 20,
                  color: palette.muted,
                ),
              ],
            ],
          ),
          const SizedBox(height: LockinSpace.md),
          Row(
            children: [
              LockinPill(
                label: applied ? 'Active' : impactLabel,
                tone: applied ? LockinTone.ok : tone,
                dot: applied,
              ),
              const SizedBox(width: LockinSpace.sm),
              Expanded(
                child: Text(
                  _footerHint(),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  textAlign: TextAlign.right,
                  style: LockinType.small(palette)
                      .copyWith(color: palette.faint, fontSize: 11.5),
                ),
              ),
            ],
          ),
          if (kind == OptimizationCardKind.systemAction && onTap != null) ...[
            const SizedBox(height: LockinSpace.md),
            LockinButton(
              label: actionLabel ?? 'Open Android Settings',
              icon: Icons.open_in_new_rounded,
              kind: LockinButtonKind.secondary,
              compact: true,
              onPressed: onTap,
            ),
          ],
        ],
      ),
    );
  }

  String _footerHint() {
    return switch (kind) {
      OptimizationCardKind.safeToggle => 'Safe while locked',
      OptimizationCardKind.systemAction => 'System setting',
      OptimizationCardKind.policyLink =>
        protectionOn ? 'Opens editor · locked' : 'Opens editor',
    };
  }
}
