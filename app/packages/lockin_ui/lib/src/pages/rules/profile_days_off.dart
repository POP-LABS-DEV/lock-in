import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'profile_draft.dart';

/// Days and inclusive ranges when a profile stays off.
class ProfileDaysOffCard extends StatelessWidget {
  const ProfileDaysOffCard({
    super.key,
    required this.dates,
    required this.onAddDay,
    required this.onAddRange,
    required this.onRemove,
  });

  final List<ProfileDateOff> dates;
  final VoidCallback onAddDay;
  final VoidCallback onAddRange;
  final ValueChanged<ProfileDateOff> onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final count = dates.length;
    return LockinCard(
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text('Days off', style: LockinType.title(palette)),
              ),
              if (count > 0)
                LockinPill(
                  label: count == 1 ? '1 day off' : '$count days off',
                  tone: LockinTone.info,
                ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            'These dates stay off, including when the profile is scheduled.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              LockinChip(label: 'Add day off', onTap: onAddDay),
              LockinChip(label: 'Add date range', onTap: onAddRange),
            ],
          ),
          if (dates.isNotEmpty) ...[
            const SizedBox(height: 8),
            for (final date in dates)
              Row(
                children: [
                  Expanded(
                    child: Text(date.label, style: LockinType.body(palette)),
                  ),
                  IconButton(
                    tooltip: 'Remove ${date.label}',
                    onPressed: () => onRemove(date),
                    icon: Icon(
                      Icons.close_rounded,
                      size: 18,
                      color: palette.muted,
                    ),
                    constraints: const BoxConstraints.tightFor(
                      width: 36,
                      height: 36,
                    ),
                    padding: EdgeInsets.zero,
                  ),
                ],
              ),
          ],
        ],
      ),
    );
  }
}
