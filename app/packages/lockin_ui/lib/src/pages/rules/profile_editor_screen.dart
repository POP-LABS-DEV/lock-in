import 'dart:async';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../lockin_tabs.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../time_span.dart';
import '../../type.dart';
import '../../weekday_strip.dart';
import 'minute_label.dart';
import 'minute_picker.dart';
import 'profile_days_off.dart';
import 'profile_draft.dart';
import 'profile_window_bar.dart';

const _weekdays = {0, 1, 2, 3, 4};
const _weekends = {5, 6};
const _everyDay = {0, 1, 2, 3, 4, 5, 6};

class ProfileEditorScreen extends StatefulWidget {
  const ProfileEditorScreen({
    super.key,
    this.draft = const ProfileDraft(),
    this.onBack,
    this.onSave,
    this.onRemove,
    this.error,
    this.showDeviceScope = false,
  });

  final ProfileDraft draft;
  final VoidCallback? onBack;
  final void Function(ProfileDraft draft)? onSave;

  /// Null hides the remove button, as for a profile that is not saved yet.
  final VoidCallback? onRemove;
  final String? error;

  /// Shows the cross-platform device scope picker (`All`, `Android`, `Linux`).
  final bool showDeviceScope;

  @override
  State<ProfileEditorScreen> createState() => _ProfileEditorScreenState();
}

class _ProfileEditorScreenState extends State<ProfileEditorScreen> {
  late final TextEditingController _name;
  late bool _enabled;
  late bool _scheduled;
  late bool _allDay;
  late Set<int> _days;
  late int _start;
  late int _end;
  late bool _hideFromAll;
  late String _deviceScope;
  late List<ProfileDateOff> _daysOff;

  @override
  void initState() {
    super.initState();
    final draft = widget.draft;
    _name = TextEditingController(text: draft.name);
    _enabled = draft.enabled;
    _scheduled = draft.scheduled;
    _allDay = draft.allDay;
    _days = {...draft.days};
    _start = draft.startMinute;
    _end = draft.endMinute;
    _hideFromAll = draft.hideFromAll;
    _deviceScope = draft.deviceScope;
    var dates = const <ProfileDateOff>[];
    for (final date in draft.disabledDates) {
      dates = withProfileDateOff(dates, date);
    }
    _daysOff = dates;
  }

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  ProfileDraft _current() {
    return ProfileDraft(
      id: widget.draft.id,
      name: _name.text.trim(),
      enabled: _enabled,
      scheduled: _scheduled,
      allDay: _allDay,
      dayStartsMinute: widget.draft.dayStartsMinute,
      days: {..._days},
      startMinute: _start,
      endMinute: _end,
      rules: widget.draft.rules,
      hideFromAll: _hideFromAll,
      deviceScope: _deviceScope,
      disabledDates: _daysOff,
    );
  }

  Future<void> _addDayOff() async {
    final now = DateTime.now();
    final picked = await showDatePicker(
      context: context,
      initialDate: now,
      firstDate: DateTime(now.year - 1),
      lastDate: DateTime(now.year + 5),
    );
    if (picked == null || !mounted) return;
    final next = withProfileDateOff(_daysOff, ProfileDateOff(start: picked));
    if (identical(next, _daysOff)) return;
    setState(() => _daysOff = next);
  }

  Future<void> _addDateRangeOff() async {
    final now = DateTime.now();
    final today = DateTime(now.year, now.month, now.day);
    final picked = await showDateRangePicker(
      context: context,
      firstDate: DateTime(now.year - 1),
      lastDate: DateTime(now.year + 5),
      initialDateRange: DateTimeRange(start: today, end: today),
    );
    if (picked == null || !mounted) return;
    final next = withProfileDateOff(
      _daysOff,
      ProfileDateOff(start: picked.start, end: picked.end),
    );
    if (identical(next, _daysOff)) return;
    setState(() => _daysOff = next);
  }

  Future<void> _pick(bool start) async {
    final picked = await pickMinuteOfDay(context, start ? _start : _end);
    if (!mounted || picked == null) return;
    setState(() {
      if (start) {
        _start = picked;
      } else {
        _end = picked;
      }
    });
  }

  bool _sameDays(Set<int> target) =>
      _days.length == target.length && _days.containsAll(target);

  String get _summary {
    final dayStart = widget.draft.dayStartsMinute;
    final allDayText = dayStart == 0
        ? 'Its rules run all day on the days you pick.'
        : 'Its rules run all day (starting ${minuteLabel(dayStart)}) on the days you pick.';
    final base = !_enabled
        ? 'Off. Its rules wait until you turn it on.'
        : !_scheduled
        ? 'On now. Its rules run until you turn it off.'
        : _allDay
        ? allDayText
        : 'Its rules run from ${minuteLabel(_start)} to ${minuteLabel(_end)} on the days you pick.';
    if (_daysOff.isEmpty) return base;
    final count = _daysOff.length == 1
        ? '1 day off is set.'
        : '${_daysOff.length} days off are set.';
    return '$base $count';
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final error = widget.error;
    final rules = widget.draft.rules;
    final statusTone = !_enabled
        ? LockinTone.neutral
        : (_scheduled ? LockinTone.info : LockinTone.ok);
    final barColor = palette.tone(statusTone);
    final scopeIndex = switch (_deviceScope) {
      'android' => 1,
      'linux' => 2,
      _ => 0,
    };

    return LockinScaffold(
      title: widget.draft.id.isEmpty ? 'New Profile' : 'Edit Profile',
      onBack: widget.onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: 'Save profile',
          onPressed: () => widget.onSave?.call(_current()),
        ),
      ),
      body: LockinList(
        children: [
          if (error != null && error.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: error),
          LockinCard(
            glow: _enabled ? barColor : null,
            borderColor: _enabled ? barColor.withValues(alpha: 0.4) : null,
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    LockinPill(
                      label: _enabled
                          ? (_scheduled ? 'Scheduled' : 'On')
                          : 'Off',
                      tone: statusTone,
                      dot: _enabled && !_scheduled,
                    ),
                    if (_scheduled) ...[
                      const SizedBox(width: 6),
                      LockinPill(
                        label: _allDay
                            ? 'All day'
                            : windowDurationLabel(_start, _end),
                        tone: LockinTone.neutral,
                      ),
                    ],
                    const Spacer(),
                    LockinSwitch(
                      value: _enabled,
                      onChanged: (value) => setState(() => _enabled = value),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Text(
                  _summary,
                  style: LockinType.title(palette).copyWith(fontSize: 16),
                ),
                if (_scheduled && !_allDay) ...[
                  const SizedBox(height: 14),
                  ProfileWindowBar(
                    startMinute: _start,
                    endMinute: _end,
                    color: _enabled ? palette.info : palette.faint,
                  ),
                ],
              ],
            ),
          ),
          LockinTextField(
            label: 'Name',
            controller: _name,
            hint: 'Work, Study, Weekend…',
            minLines: 1,
            maxLines: 1,
          ),
          LockinCard(
            padding: const EdgeInsets.all(14),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'When it is on',
                        style: LockinType.title(palette),
                      ),
                    ),
                    if (_scheduled)
                      LockinPill(
                        label: '${_days.length} of 7 days',
                        tone: LockinTone.info,
                      ),
                  ],
                ),
                const SizedBox(height: 10),
                LockinTabs(
                  labels: const ['Whenever enabled', 'On a schedule'],
                  selected: _scheduled ? 1 : 0,
                  onSelected: (index) =>
                      setState(() => _scheduled = index == 1),
                ),
                if (_scheduled) ...[
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text('All day', style: LockinType.body(palette)),
                            Text(
                              widget.draft.dayStartsMinute == 0
                                  ? 'Full day on the days you pick'
                                  : 'Follows your ${minuteLabel(widget.draft.dayStartsMinute)} day start',
                              style: LockinType.caption(palette),
                            ),
                          ],
                        ),
                      ),
                      LockinSwitch(
                        value: _allDay,
                        onChanged: (value) => setState(() => _allDay = value),
                      ),
                    ],
                  ),
                  if (!_allDay) ...[
                    const SizedBox(height: 12),
                    TimeSpan(
                      startLabel: 'Starts',
                      start: minuteLabel(_start),
                      startHint: 'Rules turn on',
                      endLabel: 'Ends',
                      end: minuteLabel(_end),
                      endHint: 'Rules turn off',
                      onStart: () => unawaited(_pick(true)),
                      onEnd: () => unawaited(_pick(false)),
                    ),
                  ],
                  const SizedBox(height: 12),
                  Text('DAYS', style: LockinType.caption(palette)),
                  const SizedBox(height: 6),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      LockinChip(
                        label: 'Weekdays',
                        selected: _sameDays(_weekdays),
                        onTap: () => setState(() => _days = {..._weekdays}),
                      ),
                      LockinChip(
                        label: 'Weekends',
                        selected: _sameDays(_weekends),
                        onTap: () => setState(() => _days = {..._weekends}),
                      ),
                      LockinChip(
                        label: 'Every day',
                        selected: _sameDays(_everyDay),
                        onTap: () => setState(() => _days = {..._everyDay}),
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  WeekdayStrip(
                    selected: _days,
                    onToggle: (day) => setState(() {
                      if (!_days.remove(day)) _days.add(day);
                    }),
                  ),
                ],
              ],
            ),
          ),
          ProfileDaysOffCard(
            dates: _daysOff,
            onAddDay: () => unawaited(_addDayOff()),
            onAddRange: () => unawaited(_addDateRangeOff()),
            onRemove: (date) => setState(() {
              _daysOff = [
                for (final item in _daysOff)
                  if (item != date) item,
              ];
            }),
          ),
          LockinCard(
            padding: EdgeInsets.zero,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (widget.showDeviceScope) ...[
                  Padding(
                    padding: const EdgeInsets.fromLTRB(14, 14, 14, 12),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Icon(
                              Icons.devices_outlined,
                              size: 18,
                              color: palette.muted,
                            ),
                            const SizedBox(width: 8),
                            Text(
                              'Applies On',
                              style: LockinType.title(palette)
                                  .copyWith(fontSize: 15),
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        LockinTabs(
                          labels: const ['All', 'Android', 'Linux'],
                          selected: scopeIndex,
                          onSelected: (index) => setState(() {
                            _deviceScope = switch (index) {
                              1 => 'android',
                              2 => 'linux',
                              _ => 'all',
                            };
                          }),
                        ),
                      ],
                    ),
                  ),
                  Divider(height: 1, color: palette.line),
                ],
                GroupRow(
                  icon: Icons.lock_outline_rounded,
                  tone: _hideFromAll ? LockinTone.accent : LockinTone.neutral,
                  title: 'Hide From All',
                  subtitle: 'These rules stay off All. Open this profile and unlock the device to see them.',
                  trailing: LockinSwitch(
                    value: _hideFromAll,
                    onChanged: (value) => setState(() => _hideFromAll = value),
                  ),
                ),
              ],
            ),
          ),
          SectionLabel(
            text: 'Rules in this profile',
            trailing: rules.isEmpty ? 'None' : '${rules.length}',
          ),
          if (rules.isEmpty)
            LockinCard(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 16),
              child: Text(
                'No rules yet. Pick this profile in a rule to add it here.',
                style: LockinType.body(palette),
              ),
            )
          else
            LockinGroup(
              children: [
                for (final rule in rules)
                  GroupRow(
                    icon: Icons.layers_outlined,
                    tone: LockinTone.neutral,
                    title: rule,
                  ),
              ],
            ),
          if (widget.onRemove != null)
            LockinCard(
              onTap: widget.onRemove,
              color: palette.tint(palette.danger, 0.06),
              borderColor: palette.danger.withValues(alpha: 0.32),
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  Icon(
                    Icons.delete_outline_rounded,
                    size: 18,
                    color: palette.danger,
                  ),
                  const SizedBox(width: 8),
                  Text(
                    'Remove profile',
                    style: LockinType.title(palette)
                        .copyWith(fontSize: 14.5, color: palette.danger),
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}
