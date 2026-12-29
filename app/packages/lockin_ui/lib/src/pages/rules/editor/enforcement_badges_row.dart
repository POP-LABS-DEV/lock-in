import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../type.dart';
import '../enforcement_badges.dart';

/// Row showing enforcement path badges for web targets.
class EnforcementBadgesRow extends StatelessWidget {
  const EnforcementBadgesRow({super.key, required this.badges});

  final EnforcementBadges badges;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: 8, bottom: 4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Enforcement paths',
            style: LockinType.caption(palette).copyWith(color: palette.accent),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              _BadgeChip(
                label: 'Extension',
                status: badges.extension,
                tooltip: badges.extensionTooltip,
                icon: Icons.extension_rounded,
              ),
              _BadgeChip(
                label: 'WebView',
                status: badges.webView,
                tooltip: badges.webViewTooltip,
                icon: Icons.web_rounded,
              ),
              _BadgeChip(
                label: 'Network',
                status: badges.network,
                tooltip: badges.networkTooltip,
                icon: Icons.vpn_lock_rounded,
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _BadgeChip extends StatelessWidget {
  const _BadgeChip({
    required this.label,
    required this.status,
    required this.tooltip,
    required this.icon,
  });

  final String label;
  final EnforcementStatus status;
  final String tooltip;
  final IconData icon;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final Color bgColor;
    final Color fgColor;
    switch (status) {
      case EnforcementStatus.available:
        bgColor = palette.ok.withValues(alpha: 0.15);
        fgColor = palette.ok;
      case EnforcementStatus.fallback:
        bgColor = palette.info.withValues(alpha: 0.15);
        fgColor = palette.info;
      case EnforcementStatus.unavailable:
        bgColor = palette.muted.withValues(alpha: 0.15);
        fgColor = palette.muted;
    }
    return Tooltip(
      message: tooltip,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
        decoration: BoxDecoration(
          color: bgColor,
          borderRadius: BorderRadius.circular(20),
          border: Border.all(color: fgColor.withValues(alpha: 0.3)),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 16, color: fgColor),
            const SizedBox(width: 6),
            Text(
              '$label ${status.icon}',
              style: LockinType.body(palette)
                  .copyWith(color: fgColor, fontWeight: FontWeight.w600),
            ),
          ],
        ),
      ),
    );
  }
}
