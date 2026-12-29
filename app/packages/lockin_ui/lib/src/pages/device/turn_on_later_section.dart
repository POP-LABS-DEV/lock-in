import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../section_label.dart';

/// Turn protection on at a date and time instead of now.
class TurnOnLaterSection extends StatelessWidget {
  const TurnOnLaterSection({
    super.key,
    required this.on,
    required this.onChanged,
    this.dateLabel,
    this.timeLabel,
    this.onDate,
    this.onTime,
  });

  final bool on;
  final ValueChanged<bool> onChanged;
  final String? dateLabel;
  final String? timeLabel;
  final VoidCallback? onDate;
  final VoidCallback? onTime;

  @override
  Widget build(BuildContext context) {
    final date = dateLabel;
    final time = timeLabel;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Turn On Later'),
        LockinGroup(
          children: [
            GroupRow(
              icon: Icons.schedule_outlined,
              tone: LockinTone.neutral,
              title: 'Turn On Later',
              subtitle: on
                  ? 'Protection stays off until this time'
                  : 'Protection turns on at a date and time',
              trailing: LockinSwitch(value: on, onChanged: onChanged),
            ),
            if (on && date != null)
              GroupRow(
                icon: Icons.calendar_today_outlined,
                tone: LockinTone.neutral,
                title: 'Date',
                subtitle: date,
                chevron: true,
                onTap: onDate,
              ),
            if (on && time != null)
              GroupRow(
                icon: Icons.access_time_rounded,
                tone: LockinTone.neutral,
                title: 'Time',
                subtitle: time,
                chevron: true,
                onTap: onTime,
              ),
          ],
        ),
      ],
    );
  }
}
