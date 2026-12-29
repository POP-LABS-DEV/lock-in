import 'dart:async';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/clock_picker.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../time_span.dart';
import '../../type.dart';
import '../../value_picker.dart';
import '../../weekday_strip.dart';
import 'alarm_clause.dart';
import 'alarm_draft.dart';
import 'alarm_sound_sheet.dart';
import 'minute_label.dart';
import 'rule_target.dart';

part 'alarm_editor_sections.dart';

class AlarmEditorScreen extends StatefulWidget {
  const AlarmEditorScreen({
    super.key,
    required this.draft,
    this.onBack,
    this.onSave,
    this.onRemove,
    this.onPickApps,
    this.error,
    this.profiles = const {},
    this.signals = const [],
    this.sounds = const [],
    this.onAddSound,
    this.onRemoveSound,
    this.onPreview,
    this.onStopPreview,
  });

  final AlarmDraft draft;
  final Map<String, String> profiles;
  final List<AlarmSignalChoice> signals;
  final List<AlarmSoundChoice> sounds;
  final Future<AlarmSoundChoice?> Function()? onAddSound;
  final Future<bool> Function(String uuid)? onRemoveSound;
  final Future<void> Function(String soundId, int volumePercent)? onPreview;
  final VoidCallback? onStopPreview;
  final VoidCallback? onBack;
  final void Function(AlarmDraft draft)? onSave;
  final VoidCallback? onRemove;
  final Future<List<RuleTarget>?> Function(List<RuleTarget> current)?
  onPickApps;
  final String? error;

  @override
  State<AlarmEditorScreen> createState() => _AlarmEditorScreenState();
}

class _AlarmEditorScreenState extends State<AlarmEditorScreen> {
  static const _intervals = <int>[1, 5, 10, 15, 30];
  static const _volumes = <int>[10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

  late final TextEditingController _title = TextEditingController(
    text: widget.draft.title,
  );
  late int _interval = widget.draft.intervalMinutes;
  late bool _window = widget.draft.window;
  late final Set<int> _days = {...widget.draft.days};
  late int _start = widget.draft.startMinute;
  late int _end = widget.draft.endMinute;
  late List<AlarmClauseDraft> _clauses = [...widget.draft.clauses];
  late List<AlarmSoundChoice> _sounds = [...widget.sounds];
  late String _soundId = widget.draft.soundId;
  late int _volume = _volumes.contains(widget.draft.volumePercent)
      ? widget.draft.volumePercent
      : 100;
  bool _previewing = false;
  String? _refusal;

  @override
  void dispose() {
    if (_previewing) widget.onStopPreview?.call();
    _title.dispose();
    super.dispose();
  }

  AlarmDraft _current() => AlarmDraft(
    id: widget.draft.id,
    title: _title.text.trim(),
    body: widget.draft.body,
    intervalMinutes: _interval,
    window: _window,
    days: {..._days},
    startMinute: _start,
    endMinute: _end,
    soundId: _soundId,
    volumePercent: _volume,
    clauses: alarmClausesForSave(_clauses),
    enabled: widget.draft.enabled,
  );

  int get _stopIndex =>
      _clauses.indexWhere((c) => c.role == AlarmRole.ringWhen);

  Future<void> _pickMinute(int current, void Function(int) apply) async {
    final picked = await pickClock(context, current);
    if (picked != null && mounted) setState(() => apply(picked));
  }

  Future<void> _pickApps(int index) async {
    final picked = await widget.onPickApps?.call(_clauses[index].targets);
    if (picked != null && mounted) {
      setState(
        () => _clauses[index] = _clauses[index].copyWith(targets: picked),
      );
    }
  }

  void _add(AlarmClauseDraft c) => setState(() {
    _clauses = [..._clauses, c];
    _refusal = null;
  });

  void _removeAt(int index) => setState(() {
    _clauses = [
      for (var i = 0; i < _clauses.length; i++)
        if (i != index) _clauses[i],
    ];
  });

  void _save() {
    if (_stopIndex < 0) {
      setState(() => _refusal = 'Pick the task that stops this alarm.');
      return;
    }
    widget.onSave?.call(_current());
  }

  String _soundName() {
    for (final s in _sounds) {
      if (s.uuid == _soundId && _soundId.isNotEmpty) return s.name;
    }
    return 'Default tone';
  }

  Future<void> _pickSound() async {
    final picked = await showAlarmSoundSheet(
      context,
      sounds: _sounds,
      selected: _soundId,
      onAdd: widget.onAddSound,
      onRemove: widget.onRemoveSound,
      onSoundsChanged: (next) => setState(() => _sounds = next),
    );
    if (picked == null || !mounted) return;
    setState(() => _soundId = picked);
    if (_previewing) unawaited(_play());
  }

  Future<void> _togglePreview() async {
    if (_previewing) {
      widget.onStopPreview?.call();
      setState(() => _previewing = false);
      return;
    }
    setState(() => _previewing = true);
    await _play();
  }

  Future<void> _play() async {
    try {
      await widget.onPreview?.call(_soundId, _volume);
    } catch (error) {
      if (!mounted) return;
      widget.onStopPreview?.call();
      setState(() {
        _previewing = false;
        _refusal = error is String ? error : 'That alarm sound did not play.';
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final error = _refusal ?? widget.error;
    return LockinScaffold(
      title: 'Edit alarm',
      onBack: widget.onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(label: 'Save alarm', onPressed: _save),
      ),
      body: LockinList(
        children: [
          if (error != null && error.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: error),
          _AlarmSectionCard(
            icon: Icons.alarm_rounded,
            title: 'Alarm',
            subtitle:
                'Rings every $_interval minutes until the stop task is done.',
            children: [
              Text('NAME', style: LockinType.caption(palette)),
              const SizedBox(height: 6),
              TextField(
                controller: _title,
                style: TextStyle(
                  color: palette.text,
                  fontSize: 16,
                  fontFamily: 'Roboto',
                ),
                decoration: const InputDecoration(hintText: 'Morning'),
              ),
              const SizedBox(height: 14),
              Text('INTERVAL', style: LockinType.caption(palette)),
              const SizedBox(height: 6),
              ValuePicker<int>(
                values: _intervals,
                selected: _interval,
                label: (v) => '$v min',
                onChanged: (v) => setState(() => _interval = v),
              ),
            ],
          ),
          _AlarmSectionCard(
            icon: Icons.tune_rounded,
            title: 'Window & Sound',
            children: [
              Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Only during a window',
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15),
                        ),
                        Text(
                          _window
                              ? '${minuteLabel(_start)} to ${minuteLabel(_end)}'
                              : 'Off. It can ring at any time.',
                          style: LockinType.small(palette),
                        ),
                      ],
                    ),
                  ),
                  LockinSwitch(
                    value: _window,
                    onChanged: (v) => setState(() => _window = v),
                  ),
                ],
              ),
              if (_window) ...[
                const SizedBox(height: 12),
                TimeSpan(
                  startLabel: 'From',
                  start: minuteLabel(_start),
                  startHint: 'Window opens',
                  endLabel: 'Until',
                  end: minuteLabel(_end),
                  endHint: 'Window closes',
                  onStart: () =>
                      unawaited(_pickMinute(_start, (m) => _start = m)),
                  onEnd: () => unawaited(_pickMinute(_end, (m) => _end = m)),
                ),
                const SizedBox(height: 10),
                Text('DAYS', style: LockinType.caption(palette)),
                const SizedBox(height: 6),
                WeekdayStrip(
                  selected: _days,
                  onToggle: (d) =>
                      setState(() => _days.remove(d) ? null : _days.add(d)),
                ),
              ],
              const SizedBox(height: 14),
              Divider(color: palette.line, height: 1),
              const SizedBox(height: 12),
              LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.music_note_outlined,
                    title: 'Sound',
                    subtitle: _soundName(),
                    chevron: true,
                    onTap: () => unawaited(_pickSound()),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Text('VOLUME', style: LockinType.caption(palette)),
              Text(
                'Volume keys cannot change this.',
                style: LockinType.small(palette),
              ),
              const SizedBox(height: 6),
              ValuePicker<int>(
                values: _volumes,
                selected: _volume,
                label: (v) => '$v%',
                onChanged: (v) {
                  setState(() => _volume = v);
                  if (_previewing) unawaited(_play());
                },
              ),
              const SizedBox(height: 10),
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: _previewing ? 'Stop' : 'Play alarm',
                  kind: LockinButtonKind.secondary,
                  icon: _previewing
                      ? Icons.stop_rounded
                      : Icons.play_arrow_rounded,
                  onPressed: widget.onPreview == null
                      ? null
                      : () => unawaited(_togglePreview()),
                ),
              ),
            ],
          ),
          _AlarmStopQuietCard(
            clauses: _clauses,
            stopIndex: _stopIndex,
            signals: widget.signals,
            profiles: widget.profiles,
            canPickApps: widget.onPickApps != null,
            onAdd: _add,
            onChange: (i, next) => setState(() => _clauses[i] = next),
            onRemove: _removeAt,
            onPickApps: (i) => unawaited(_pickApps(i)),
          ),
          if (widget.onRemove != null)
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Remove alarm',
                kind: LockinButtonKind.quiet,
                onPressed: widget.onRemove,
              ),
            ),
        ],
      ),
    );
  }
}
