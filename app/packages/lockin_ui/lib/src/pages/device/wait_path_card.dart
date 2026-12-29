import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';

/// Where a wait sits: on the level delay, as its own route, or after earlier steps.
class WaitPathCard extends StatelessWidget {
  const WaitPathCard({super.key, required this.selectedId, this.onSelected});

  /// `level`, `alone`, or `after`.
  final String selectedId;
  final ValueChanged<String>? onSelected;

  @override
  Widget build(BuildContext context) {
    return LockinGroup(
      children: [
        _row(
          id: 'level',
          icon: Icons.schedule_rounded,
          title: 'On the level',
          subtitle: 'None, 5 minutes, up through 1 day',
        ),
        _row(
          id: 'alone',
          icon: Icons.alt_route_rounded,
          title: 'Its own route',
          subtitle: 'The wait is the only step',
        ),
        _row(
          id: 'after',
          icon: Icons.hourglass_bottom_rounded,
          title: 'After the earlier steps',
          subtitle: 'It starts once those steps pass',
        ),
      ],
    );
  }

  Widget _row({
    required String id,
    required IconData icon,
    required String title,
    required String subtitle,
  }) {
    final selected = selectedId == id;
    return GroupRow(
      icon: icon,
      tone: selected ? LockinTone.accent : LockinTone.neutral,
      title: title,
      subtitle: subtitle,
      trailing: selected ? const Icon(Icons.check_rounded, size: 18) : null,
      onTap: onSelected == null ? null : () => onSelected!(id),
    );
  }
}
