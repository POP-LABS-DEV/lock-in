import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../components/disabled_row.dart';
import '../../../lockin_switch.dart';
import '../../../type.dart';

/// Unified toggle tile with an optional item count and optional disabled reason.
class OptionTile extends StatelessWidget {
  const OptionTile({
    super.key,
    required this.name,
    required this.value,
    this.count,
    this.onChanged,
    this.disabledReason,
    this.subtitle,
  });

  final String name;
  final int? count;
  final bool value;
  final ValueChanged<bool>? onChanged;
  final String? disabledReason;
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final reason = disabledReason;
    final disabled = reason != null && reason.isNotEmpty;
    final itemCount = count;
    final sub = subtitle;
    final toggle = disabled ? null : onChanged;

    final row = InkWell(
      onTap: toggle == null ? null : () => toggle(!value),
      borderRadius: BorderRadius.circular(LockinRadius.control),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: LockinSpace.lg,
          vertical: 12,
        ),
        child: Row(
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    name,
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  if (sub != null && sub.isNotEmpty) ...[
                    const SizedBox(height: 2),
                    Text(sub, style: LockinType.small(palette)),
                  ],
                ],
              ),
            ),
            if (itemCount != null) ...[
              const SizedBox(width: LockinSpace.sm),
              Text('$itemCount', style: LockinType.small(palette)),
            ],
            const SizedBox(width: LockinSpace.md),
            LockinSwitch(value: value, onChanged: toggle),
          ],
        ),
      ),
    );

    if (disabled) {
      return DisabledRow(reason: reason, child: row);
    }
    return row;
  }
}
