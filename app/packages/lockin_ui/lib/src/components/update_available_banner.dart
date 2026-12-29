import 'package:flutter/material.dart';

import '../colors.dart';
import '../lockin_button.dart';
import '../lockin_card.dart';
import '../type.dart';

class UpdateAvailableBanner extends StatelessWidget {
  const UpdateAvailableBanner({
    super.key,
    required this.version,
    required this.onOpen,
    this.onDismiss,
    this.blockedByOverwrite = false,
  });

  final String version;
  final VoidCallback onOpen;
  final VoidCallback? onDismiss;
  final bool blockedByOverwrite;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final accent = blockedByOverwrite ? palette.danger : palette.accent;
    return LockinCard(
      color: palette.tint(accent, 0.08),
      borderColor: accent.withValues(alpha: 0.28),
      padding: const EdgeInsets.fromLTRB(14, 12, 12, 12),
      child: Row(
        children: [
          Icon(
            blockedByOverwrite
                ? Icons.lock_outline_rounded
                : Icons.system_update_alt_rounded,
            size: 20,
            color: accent,
          ),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Lock-In v$version available',
                  style: LockinType.title(palette),
                ),
                const SizedBox(height: 2),
                Text(
                  blockedByOverwrite
                      ? 'Turn off Protect App From Overwrite to install'
                      : 'Signed release ready to install',
                  style: LockinType.caption(palette),
                ),
              ],
            ),
          ),
          const SizedBox(width: LockinSpace.sm),
          LockinButton(
            label: 'Update',
            kind: LockinButtonKind.secondary,
            onPressed: onOpen,
          ),
          if (onDismiss != null) ...[
            const SizedBox(width: 4),
            IconButton(
              onPressed: onDismiss,
              tooltip: 'Dismiss update banner',
              icon: Icon(Icons.close_rounded, size: 18, color: palette.muted),
              visualDensity: VisualDensity.compact,
            ),
          ],
        ],
      ),
    );
  }
}
