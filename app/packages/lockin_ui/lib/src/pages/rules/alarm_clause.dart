import 'dart:async';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../time_span.dart';
import '../../type.dart';
import '../../weekday_strip.dart';
import 'alarm_draft.dart';
import 'choice_row.dart';
import 'minute_label.dart';
import 'minute_picker.dart';

/// One alarm condition. The editor keeps the name and the interval chips.
class AlarmClause extends StatelessWidget {
  const AlarmClause({
    super.key,
    required this.draft,
    this.signals = const [],
    this.profiles = const {},
    this.onChanged,
    this.onRemove,
    this.onPickApps,
  });

  final AlarmClauseDraft draft;
  final List<AlarmSignalChoice> signals;
  final Map<String, String> profiles;
  final ValueChanged<AlarmClauseDraft>? onChanged;
  final VoidCallback? onRemove;
  final VoidCallback? onPickApps;

  static const _starts = <int>[6 * 60, 7 * 60, 8 * 60, 9 * 60];
  static const _ends = <int>[8 * 60, 9 * 60, 17 * 60, 22 * 60];
  static const _minuteCounts = <int>[15, 30, 60, 120];
  static const _openCounts = <int>[1, 3, 5, 10];

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinGroup(
      children: [
        GroupRow(
          icon: _icon,
          title: _title,
          subtitle: alarmClauseSentence(draft),
          trailing: onRemove == null
              ? null
              : LockinButton(
                  label: 'Remove',
                  kind: LockinButtonKind.quiet,
                  onPressed: onRemove,
                ),
        ),
        if (draft.kind == AlarmClauseKind.window) ..._window(context, palette),
        if (draft.kind == AlarmClauseKind.signalDone) _signals(),
        if (draft.kind == AlarmClauseKind.quotaReached) ..._quota(),
        if (draft.kind == AlarmClauseKind.appOpen) _apps(),
        if (draft.kind == AlarmClauseKind.profile) _profileChips(),
      ],
    );
  }

  IconData get _icon {
    return switch (draft.kind) {
      AlarmClauseKind.window => Icons.schedule,
      AlarmClauseKind.signalDone => Icons.notifications_none,
      AlarmClauseKind.quotaReached => Icons.hourglass_bottom,
      AlarmClauseKind.appOpen => Icons.apps_outlined,
      AlarmClauseKind.profile => Icons.layers_outlined,
    };
  }

  String get _title {
    return switch (draft.kind) {
      AlarmClauseKind.window =>
        draft.role == AlarmRole.ringWhen
            ? 'Only during a window'
            : 'Quiet during a window',
      AlarmClauseKind.signalDone => 'Signal done',
      AlarmClauseKind.quotaReached => 'App time',
      AlarmClauseKind.appOpen => 'While an app is open',
      AlarmClauseKind.profile => 'While a profile is on',
    };
  }

  List<Widget> _window(BuildContext context, LockinPalette palette) {
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            TimeSpan(
              startLabel: 'From',
              start: minuteLabel(draft.startMinute),
              startHint: 'Tap to set the time',
              endLabel: 'Until',
              end: minuteLabel(draft.endMinute),
              endHint: 'Tap to set the time',
              onStart: () => unawaited(_pick(context, draft.startMinute, true)),
              onEnd: () => unawaited(_pick(context, draft.endMinute, false)),
            ),
            const SizedBox(height: 12),
            Text('DAYS', style: LockinType.caption(palette)),
            const SizedBox(height: 8),
            WeekdayStrip(
              selected: draft.days,
              onToggle: (day) {
                final next = {...draft.days};
                if (!next.remove(day)) next.add(day);
                onChanged?.call(draft.copyWith(days: next));
              },
            ),
            const SizedBox(height: 12),
            Text('FROM', style: LockinType.caption(palette)),
            const SizedBox(height: 8),
            ChoiceRow<int>(
              labels: [
                for (final minute in _shown(_starts, draft.startMinute))
                  shortMinute(minute),
              ],
              values: _shown(_starts, draft.startMinute),
              selected: draft.startMinute,
              onSelected: (value) =>
                  onChanged?.call(draft.copyWith(startMinute: value)),
            ),
            const SizedBox(height: 12),
            Text('UNTIL', style: LockinType.caption(palette)),
            const SizedBox(height: 8),
            ChoiceRow<int>(
              labels: [
                for (final minute in _shown(_ends, draft.endMinute))
                  shortMinute(minute),
              ],
              values: _shown(_ends, draft.endMinute),
              selected: draft.endMinute,
              onSelected: (value) =>
                  onChanged?.call(draft.copyWith(endMinute: value)),
            ),
          ],
        ),
      ),
    ];
  }

  Future<void> _pick(BuildContext context, int current, bool start) async {
    final picked = await pickMinuteOfDay(context, current);
    if (picked == null || !context.mounted) return;
    onChanged?.call(
      start
          ? draft.copyWith(startMinute: picked)
          : draft.copyWith(endMinute: picked),
    );
  }

  Widget _signals() {
    final choices = [
      ...signals,
      if (draft.signalId.isNotEmpty &&
          !signals.any(
            (signal) =>
                signal.extensionId == draft.signalExtensionId &&
                signal.id == draft.signalId,
          ))
        AlarmSignalChoice(
          extensionId: draft.signalExtensionId,
          id: draft.signalId,
          label: draft.signalLabel.isEmpty ? draft.signalId : draft.signalLabel,
        ),
    ];
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          for (final signal in choices)
            LockinChip(
              label: signal.label,
              selected:
                  signal.extensionId == draft.signalExtensionId &&
                  signal.id == draft.signalId,
              onTap: () => onChanged?.call(
                draft.copyWith(
                  signalExtensionId: signal.extensionId,
                  signalId: signal.id,
                  signalLabel: signal.label,
                ),
              ),
            ),
        ],
      ),
    );
  }

  List<Widget> _quota() {
    final counts = draft.metric == AlarmQuotaMetric.opens
        ? _openCounts
        : _minuteCounts;
    final suffix = draft.metric == AlarmQuotaMetric.opens ? '' : ' min';
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ChoiceRow<AlarmQuotaMetric>(
              labels: const ['Minutes', 'Opens'],
              values: const [AlarmQuotaMetric.minutes, AlarmQuotaMetric.opens],
              selected: draft.metric,
              onSelected: (value) => onChanged?.call(
                draft.copyWith(
                  metric: value,
                  minutes: value == AlarmQuotaMetric.opens ? 1 : 30,
                ),
              ),
            ),
            const SizedBox(height: 12),
            ChoiceRow<int>(
              labels: [
                for (final count in _shown(counts, draft.minutes))
                  '$count$suffix',
              ],
              values: _shown(counts, draft.minutes),
              selected: draft.minutes,
              onSelected: (value) =>
                  onChanged?.call(draft.copyWith(minutes: value)),
            ),
            const SizedBox(height: 12),
            _apps(),
          ],
        ),
      ),
    ];
  }

  Widget _apps() {
    final names = [
      for (final target in draft.targets)
        if (target.name.isNotEmpty) target.name else target.package,
    ].where((name) => name.isNotEmpty).join(', ');
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
      child: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: names.isEmpty ? 'Choose apps' : names,
          kind: LockinButtonKind.secondary,
          icon: Icons.apps_outlined,
          onPressed: onPickApps,
        ),
      ),
    );
  }

  Widget _profileChips() {
    final entries = profiles.entries.toList();
    if (draft.profileId.isNotEmpty && !profiles.containsKey(draft.profileId)) {
      entries.add(
        MapEntry(
          draft.profileId,
          draft.profileLabel.isEmpty ? 'Untitled profile' : draft.profileLabel,
        ),
      );
    }
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          for (final entry in entries)
            LockinChip(
              label: entry.value.isEmpty ? 'Untitled profile' : entry.value,
              selected: entry.key == draft.profileId,
              onTap: () => onChanged?.call(
                draft.copyWith(
                  profileId: entry.key,
                  profileLabel: entry.value.isEmpty
                      ? 'Untitled profile'
                      : entry.value,
                ),
              ),
            ),
        ],
      ),
    );
  }

  List<int> _shown(List<int> presets, int current) {
    if (presets.contains(current)) return presets;
    return [...presets.take(presets.length - 1), current];
  }
}
