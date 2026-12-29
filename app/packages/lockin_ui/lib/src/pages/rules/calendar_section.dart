import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import '../../value_picker.dart';
import 'editor/editor_card.dart';

const calendarExtensionId = 'lock-in.extension.calendar';

const calendarGapSignalId = 'largest_gap_minutes';

const calendarUnloggedSignalId = 'unlogged_minutes_today';

const calendarGapMinuteChoices = <int>[15, 30, 45, 60, 90, 120, 180];

const calendarUnloggedMinuteChoices = <int>[15, 30, 45, 60, 90, 120, 180, 240];

/// Gap and blank-day thresholds. A null minute value means that check is off.
class CalendarSection extends StatelessWidget {
  const CalendarSection({
    super.key,
    required this.gapMinutes,
    required this.unloggedMinutes,
    required this.failClosed,
    required this.onGapMinutesChanged,
    required this.onUnloggedMinutesChanged,
    required this.onFailClosedChanged,
    this.onOpenSettings,
    this.editable = true,
    this.collapsible = false,
  });

  final int? gapMinutes;
  final int? unloggedMinutes;
  final bool failClosed;
  final bool editable;
  final bool collapsible;
  final ValueChanged<int?> onGapMinutesChanged;
  final ValueChanged<int?> onUnloggedMinutesChanged;
  final ValueChanged<bool> onFailClosedChanged;
  final VoidCallback? onOpenSettings;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final active = gapMinutes != null || unloggedMinutes != null;
    final parts = <String>[
      if (gapMinutes != null) 'Gap ${gapMinutes}m',
      if (unloggedMinutes != null) 'Blank ${unloggedMinutes}m',
    ];
    return EditorCard(
      title: 'Calendar',
      trailing: active ? parts.join(' · ') : 'Off',
      collapsible: collapsible,
      initiallyExpanded: !collapsible || active,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Block when an unlogged gap or daily blank total passes a threshold.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.event_busy_outlined,
                tone: gapMinutes != null
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Block when a gap is too long',
                subtitle: gapMinutes == null
                    ? 'Off'
                    : 'Any unlogged gap of at least $gapMinutes min',
                trailing: LockinSwitch(
                  value: gapMinutes != null,
                  onChanged: editable
                      ? (value) => onGapMinutesChanged(value ? 30 : null)
                      : null,
                ),
              ),
              if (gapMinutes != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
                  child: ValuePicker<int>(
                    values: _choices(calendarGapMinuteChoices, gapMinutes!),
                    selected: gapMinutes!,
                    label: (value) => '$value min',
                    onChanged: editable ? onGapMinutesChanged : null,
                  ),
                ),
              GroupRow(
                icon: Icons.hourglass_bottom_outlined,
                tone: unloggedMinutes != null
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Block when the day is too blank',
                subtitle: unloggedMinutes == null
                    ? 'Off'
                    : 'At least $unloggedMinutes min unlogged today',
                trailing: LockinSwitch(
                  value: unloggedMinutes != null,
                  onChanged: editable
                      ? (value) => onUnloggedMinutesChanged(value ? 60 : null)
                      : null,
                ),
              ),
              if (unloggedMinutes != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
                  child: ValuePicker<int>(
                    values: _choices(
                      calendarUnloggedMinuteChoices,
                      unloggedMinutes!,
                    ),
                    selected: unloggedMinutes!,
                    label: (value) => '$value min',
                    onChanged: editable ? onUnloggedMinutesChanged : null,
                  ),
                ),
              GroupRow(
                icon: Icons.lock_outline,
                tone: failClosed ? LockinTone.accent : LockinTone.neutral,
                title: 'Block if the calendar cannot be read',
                subtitle: 'Block when today\'s log is missing',
                trailing: LockinSwitch(
                  value: failClosed,
                  onChanged: editable ? onFailClosedChanged : null,
                ),
              ),
            ],
          ),
          if (onOpenSettings != null) ...[
            const SizedBox(height: 12),
            LockinButton(
              label: 'Calendar settings',
              kind: LockinButtonKind.quiet,
              onPressed: editable ? onOpenSettings : null,
            ),
          ],
        ],
      ),
    );
  }
}

List<int> _choices(List<int> base, int selected) {
  if (base.contains(selected)) return base;
  return [...base, selected]..sort();
}
