import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import 'editor/editor_card.dart';

const lychnikonExtensionId = 'lock-in.extension.chrisalexanderpop.lychnikon';

/// Whether a Lychnikon condition checks active incompletion, missed-day penalty, or both.
enum LychnikonMatchMode { incompleteOnly, missedOnly, both }

const lychnikonRoutinesCatalog = <({String id, String label, String subtitle})>[
  (
    id: 'morning',
    label: 'Morning prayers',
    subtitle: 'Block until the morning routine is done',
  ),
  (
    id: 'evening',
    label: 'Evening prayers',
    subtitle: 'Block until the evening routine is done',
  ),
  (
    id: 'readings',
    label: 'Daily readings',
    subtitle: "Block until today's readings are done",
  ),
  (
    id: 'weekday_prayers',
    label: 'Weekday prayers',
    subtitle: "Block until today's weekday prayers are done",
  ),
  (
    id: 'evening_plains',
    label: 'Evening plains',
    subtitle: "Block until today's evening plains are done",
  ),
];

/// Friendly Lychnikon prayer-completion & penalty configuration card.
class LychnikonSection extends StatelessWidget {
  const LychnikonSection({
    super.key,
    required this.routines,
    required this.penaltyEnabled,
    required this.penaltyDays,
    required this.failClosed,
    required this.onRoutinesChanged,
    required this.onPenaltyEnabledChanged,
    required this.onPenaltyDaysChanged,
    required this.onFailClosedChanged,
    this.matchMode,
    this.onMatchModeChanged,
    this.editable = true,
    this.collapsible = false,
  });

  final Set<String> routines;
  final bool penaltyEnabled;
  final int penaltyDays;
  final bool failClosed;
  final LychnikonMatchMode? matchMode;
  final ValueChanged<LychnikonMatchMode>? onMatchModeChanged;
  final bool editable;
  final bool collapsible;
  final ValueChanged<Set<String>> onRoutinesChanged;
  final ValueChanged<bool> onPenaltyEnabledChanged;
  final ValueChanged<int> onPenaltyDaysChanged;
  final ValueChanged<bool> onFailClosedChanged;

  LychnikonMatchMode get _effectiveMode =>
      matchMode ??
      (penaltyEnabled
          ? LychnikonMatchMode.both
          : LychnikonMatchMode.incompleteOnly);

  void _toggleRoutine(String id) {
    if (!editable) return;
    final next = {...routines};
    if (!next.remove(id)) next.add(id);
    onRoutinesChanged(next);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final days = penaltyDays.clamp(1, 14);
    final active = routines.isNotEmpty;
    final mode = _effectiveMode;
    final showDays =
        mode == LychnikonMatchMode.missedOnly ||
        mode == LychnikonMatchMode.both;
    return EditorCard(
      title: 'Lychnikon',
      trailing: active ? '${routines.length} selected' : 'Off',
      collapsible: collapsible,
      initiallyExpanded: !collapsible || active,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(switch (mode) {
            LychnikonMatchMode.missedOnly => 'Block for a set number of days after a selected routine is missed.',
            LychnikonMatchMode.both =>
              'Block while selected routines are incomplete, or after a miss.',
            LychnikonMatchMode.incompleteOnly =>
              'Block until selected routines are completed.',
          }, style: LockinType.small(palette)),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              for (final item in lychnikonRoutinesCatalog)
                GroupRow(
                  icon: Icons.menu_book_outlined,
                  tone: routines.contains(item.id)
                      ? LockinTone.accent
                      : LockinTone.neutral,
                  title: item.label,
                  subtitle: item.subtitle,
                  trailing: LockinSwitch(
                    value: routines.contains(item.id),
                    onChanged: editable ? (_) => _toggleRoutine(item.id) : null,
                  ),
                  onTap: editable ? () => _toggleRoutine(item.id) : null,
                ),
            ],
          ),
          if (routines.isNotEmpty) ...[
            const SizedBox(height: 12),
            if (onMatchModeChanged != null) ...[
              Container(
                padding: const EdgeInsets.all(4),
                decoration: BoxDecoration(
                  color: palette.background,
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  border: Border.all(color: palette.line),
                ),
                child: Row(
                  children: [
                    for (final option in const [
                      (LychnikonMatchMode.incompleteOnly, 'Incomplete'),
                      (LychnikonMatchMode.missedOnly, 'Missed penalty'),
                      (LychnikonMatchMode.both, 'Both'),
                    ])
                      Expanded(
                        child: GestureDetector(
                          onTap: editable
                              ? () => onMatchModeChanged!(option.$1)
                              : null,
                          child: AnimatedContainer(
                            duration: const Duration(milliseconds: 160),
                            padding: const EdgeInsets.symmetric(
                              vertical: 8,
                              horizontal: 4,
                            ),
                            decoration: BoxDecoration(
                              color: mode == option.$1
                                  ? palette.accent
                                  : Colors.transparent,
                              borderRadius: BorderRadius.circular(
                                LockinRadius.pill,
                              ),
                            ),
                            alignment: Alignment.center,
                            child: FittedBox(
                              fit: BoxFit.scaleDown,
                              child: Text(
                                option.$2,
                                maxLines: 1,
                                style: LockinType.small(palette).copyWith(
                                  fontSize: 12.5,
                                  fontWeight: FontWeight.w700,
                                  color: mode == option.$1
                                      ? palette.onAccent
                                      : palette.muted,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(height: 10),
            ],
            LockinGroup(
              children: [
                if (onMatchModeChanged == null)
                  GroupRow(
                    icon: Icons.event_busy_outlined,
                    tone: penaltyEnabled
                        ? LockinTone.accent
                        : LockinTone.neutral,
                    title: 'Lock on missed routine (multi-day penalty)',
                    subtitle: 'Also block for a set number of days after a missed routine',
                    trailing: LockinSwitch(
                      value: penaltyEnabled,
                      onChanged: editable ? onPenaltyEnabledChanged : null,
                    ),
                  ),
                if (showDays)
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 10,
                    ),
                    child: Row(
                      children: [
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Text(
                                'Penalty days',
                                style: LockinType.title(palette)
                                    .copyWith(fontSize: 15),
                              ),
                              const SizedBox(height: 2),
                              Text(
                                '$days ${days == 1 ? 'day' : 'days'} after a miss (06:00 rollover)',
                                style: LockinType.small(palette),
                              ),
                            ],
                          ),
                        ),
                        IconButton(
                          tooltip: 'Fewer penalty days',
                          onPressed: editable && days > 1
                              ? () => onPenaltyDaysChanged(days - 1)
                              : null,
                          icon: const Icon(Icons.remove_circle_outline),
                        ),
                        Text(
                          '$days',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 16),
                        ),
                        IconButton(
                          tooltip: 'More penalty days',
                          onPressed: editable && days < 14
                              ? () => onPenaltyDaysChanged(days + 1)
                              : null,
                          icon: const Icon(Icons.add_circle_outline),
                        ),
                      ],
                    ),
                  ),
                GroupRow(
                  icon: Icons.lock_outline,
                  tone: failClosed ? LockinTone.accent : LockinTone.neutral,
                  title: 'Block if Lychnikon is unavailable (fail-closed)',
                  subtitle: 'Block when Lychnikon data cannot be read instead of allowing',
                  trailing: LockinSwitch(
                    value: failClosed,
                    onChanged: editable ? onFailClosedChanged : null,
                  ),
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}
