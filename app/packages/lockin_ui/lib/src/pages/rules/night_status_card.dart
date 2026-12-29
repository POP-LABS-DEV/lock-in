import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../type.dart';

class NightStatusCard extends StatelessWidget {
  const NightStatusCard({
    super.key,
    required this.status,
    this.onEnd,
    this.onCancel,
    this.confirming = false,
    this.busy = false,
    this.error,
  });

  final String status;
  final VoidCallback? onEnd;
  final VoidCallback? onCancel;
  final bool confirming;
  final bool busy;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fault = error;
    final active = onEnd != null;
    return LockinCard(
      sideBar: active ? palette.info : palette.line,
      color: active ? palette.tint(palette.info, 0.06) : null,
      borderColor: active ? palette.info.withValues(alpha: 0.28) : null,
      padding: const EdgeInsets.all(14),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              IconBadge(
                icon: Icons.nightlight_outlined,
                tone: active ? LockinTone.info : LockinTone.neutral,
                tinted: true,
                size: 36,
              ),
              const SizedBox(width: 12),
              Expanded(child: Text(status, style: LockinType.title(palette))),
              if (onEnd != null && !confirming)
                LockinButton(
                  label: 'End tonight',
                  kind: LockinButtonKind.secondary,
                  compact: true,
                  onPressed: busy ? null : onEnd,
                ),
            ],
          ),
          if (confirming) ...[
            const SizedBox(height: 10),
            Text(
              'Night ends on this device until wake. Other rules stay on.',
              style: LockinType.body(palette),
            ),
          ],
          if (fault != null && fault.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text(
              fault,
              style: LockinType.small(palette).copyWith(color: palette.danger),
            ),
          ],
          if (confirming && onEnd != null) ...[
            const SizedBox(height: 12),
            LockinButton(label: 'End tonight', onPressed: busy ? null : onEnd),
            const SizedBox(height: 4),
            LockinButton(
              label: 'Cancel',
              kind: LockinButtonKind.quiet,
              onPressed: busy ? null : onCancel,
            ),
          ],
        ],
      ),
    );
  }
}
