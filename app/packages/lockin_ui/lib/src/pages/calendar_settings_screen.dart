import 'package:flutter/material.dart';

import '../app_row.dart';
import '../colors.dart';
import '../components/clock_picker.dart';
import '../components/disabled_row.dart';
import '../components/grouped_check_list.dart';
import '../extension_row.dart';
import '../lockin_button.dart';
import '../lockin_group.dart';
import '../lockin_list.dart';
import '../lockin_scaffold.dart';
import '../lockin_switch.dart';
import '../notice_banner.dart';
import '../section_label.dart';
import '../value_picker.dart';
import 'rules/minute_label.dart';

const calendarActivityBuckets = <String>[
  'Work',
  'Study',
  'Gym',
  'Entertainment',
];

const calendarGraceChoices = <int>[0, 15, 30, 45, 60, 90, 120];

const calendarBlockChoices = <int>[5, 10, 15, 20, 30, 45, 60];

/// A calendar the phone can see. Actuals needs [writable].
class CalendarAccount {
  const CalendarAccount({
    required this.id,
    required this.name,
    this.writable = true,
  });

  final String id;
  final String name;
  final bool writable;
}

/// An installed app that can be mapped onto a broad bucket.
class CalendarAppChoice {
  const CalendarAppChoice({
    required this.packageId,
    required this.label,
    this.icon = Icons.apps_outlined,
  });

  final String packageId;
  final String label;
  final IconData icon;
}

/// What the phone writes, and which apps count as which broad activity.
class CalendarSettings {
  const CalendarSettings({
    this.actualsCalendarId = '',
    this.planCalendarId = '',
    this.dayStartMinute = 8 * 60,
    this.firstUnlock = false,
    this.graceMinutes = 30,
    this.minBlockMinutes = 15,
    this.bucketApps = const {},
  });

  final String actualsCalendarId;
  final String planCalendarId;
  final int dayStartMinute;
  final bool firstUnlock;
  final int graceMinutes;
  final int minBlockMinutes;

  /// Package ids by bucket name. Scattered is not a bucket here.
  final Map<String, Set<String>> bucketApps;

  Set<String> appsIn(String bucket) => bucketApps[bucket] ?? const {};

  CalendarSettings copyWith({
    String? actualsCalendarId,
    String? planCalendarId,
    int? dayStartMinute,
    bool? firstUnlock,
    int? graceMinutes,
    int? minBlockMinutes,
    Map<String, Set<String>>? bucketApps,
    bool clearPlan = false,
  }) {
    return CalendarSettings(
      actualsCalendarId: actualsCalendarId ?? this.actualsCalendarId,
      planCalendarId: clearPlan ? '' : (planCalendarId ?? this.planCalendarId),
      dayStartMinute: dayStartMinute ?? this.dayStartMinute,
      firstUnlock: firstUnlock ?? this.firstUnlock,
      graceMinutes: graceMinutes ?? this.graceMinutes,
      minBlockMinutes: minBlockMinutes ?? this.minBlockMinutes,
      bucketApps: bucketApps ?? this.bucketApps,
    );
  }
}

class CalendarSettingsScreen extends StatefulWidget {
  const CalendarSettingsScreen({
    super.key,
    this.initial = const CalendarSettings(),
    this.calendars = const [],
    this.apps = const [],
    this.fault,
    this.onChanged,
    this.onRequestAccess,
    this.onBack,
  });

  final CalendarSettings initial;
  final List<CalendarAccount> calendars;
  final List<CalendarAppChoice> apps;
  final String? fault;
  final ValueChanged<CalendarSettings>? onChanged;
  final VoidCallback? onRequestAccess;
  final VoidCallback? onBack;

  @override
  State<CalendarSettingsScreen> createState() => _CalendarSettingsScreenState();
}

class _CalendarSettingsScreenState extends State<CalendarSettingsScreen> {
  late CalendarSettings _settings = widget.initial;

  @override
  void didUpdateWidget(covariant CalendarSettingsScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.initial != widget.initial) _settings = widget.initial;
  }

  void _update(CalendarSettings next) {
    setState(() => _settings = next);
    widget.onChanged?.call(next);
  }

  void _toggleApp(String key) {
    final split = key.split('\n');
    if (split.length != 2) return;
    final bucket = split[0];
    final packageId = split[1];
    final next = <String, Set<String>>{};
    for (final name in calendarActivityBuckets) {
      final current = {..._settings.appsIn(name)};
      if (name == bucket) {
        if (current.contains(packageId)) {
          current.remove(packageId);
        } else {
          current.add(packageId);
        }
      } else {
        current.remove(packageId);
      }
      next[name] = current;
    }
    _update(_settings.copyWith(bucketApps: next));
  }

  @override
  Widget build(BuildContext context) {
    final settings = _settings;
    final writable = [
      for (final calendar in widget.calendars)
        if (calendar.writable) calendar,
    ];
    final fault = widget.fault;
    final dayStart = GroupRow(
      icon: Icons.schedule_outlined,
      tone: LockinTone.neutral,
      title: 'Day start',
      value: minuteLabel(settings.dayStartMinute),
      onTap: () async {
        final picked = await pickClock(context, settings.dayStartMinute);
        if (picked == null) return;
        _update(settings.copyWith(dayStartMinute: picked));
      },
    );
    return LockinScaffold(
      title: 'Calendar',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          const NoticeBanner(
            tone: NoticeTone.warning,
            message:
                '$wipFeatureWarning Calendar logging is half-baked; Linux desktop only writes a local file and does not sync shared Actuals.',
          ),
          if (fault != null)
            NoticeBanner(message: fault, tone: NoticeTone.warning),
          const SectionLabel(text: 'Calendars'),
          if (writable.isEmpty)
            const NoticeBanner(
              message: 'No writable calendar yet. Allow calendar access, then pick Actuals.',
            )
          else
            for (final calendar in writable)
              AppRow(
                icon: Icons.calendar_month_outlined,
                title: calendar.name,
                subtitle: 'Actuals',
                checked: settings.actualsCalendarId == calendar.id,
                onTap: () =>
                    _update(settings.copyWith(actualsCalendarId: calendar.id)),
              ),
          if (widget.calendars.isNotEmpty) ...[
            AppRow(
              icon: Icons.event_note_outlined,
              title: 'No plan calendar',
              subtitle: 'Optional. Read only.',
              checked: settings.planCalendarId.isEmpty,
              onTap: () => _update(settings.copyWith(clearPlan: true)),
            ),
            for (final calendar in widget.calendars)
              AppRow(
                icon: Icons.event_outlined,
                title: calendar.name,
                subtitle: 'Plan, read only',
                checked: settings.planCalendarId == calendar.id,
                onTap: () =>
                    _update(settings.copyWith(planCalendarId: calendar.id)),
              ),
          ],
          if (widget.onRequestAccess != null)
            LockinButton(
              label: 'Allow calendar access',
              kind: LockinButtonKind.secondary,
              onPressed: widget.onRequestAccess,
            ),
          const SectionLabel(text: 'Day'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.phone_android_outlined,
                tone: settings.firstUnlock
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'First phone unlock',
                subtitle: 'The log starts when the phone is first unlocked',
                trailing: LockinSwitch(
                  value: settings.firstUnlock,
                  onChanged: (value) =>
                      _update(settings.copyWith(firstUnlock: value)),
                ),
              ),
              if (settings.firstUnlock)
                DisabledRow(
                  reason: 'Day start follows the first unlock.',
                  child: dayStart,
                )
              else
                dayStart,
            ],
          ),
          const SectionLabel(text: 'Grace'),
          ValuePicker<int>(
            values: _with(calendarGraceChoices, settings.graceMinutes),
            selected: settings.graceMinutes,
            label: (value) => value == 0 ? 'No grace' : '$value min',
            onChanged: (value) =>
                _update(settings.copyWith(graceMinutes: value)),
          ),
          const SectionLabel(text: 'Minimum block'),
          ValuePicker<int>(
            values: _with(calendarBlockChoices, settings.minBlockMinutes),
            selected: settings.minBlockMinutes,
            label: (value) => '$value min',
            onChanged: (value) =>
                _update(settings.copyWith(minBlockMinutes: value)),
          ),
          const SectionLabel(text: 'Buckets'),
          const NoticeBanner(
            message: 'Scattered is the rapid-switching bucket. It is filled in for you. It is not a list of apps.',
          ),
          if (widget.apps.isEmpty)
            const NoticeBanner(message: 'No apps to map yet.')
          else
            GroupedCheckList<String>(
              groups: [
                for (final bucket in calendarActivityBuckets)
                  CheckGroup(
                    title: bucket,
                    items: [
                      for (final app in widget.apps)
                        CheckItem(
                          value: '$bucket\n${app.packageId}',
                          title: app.label,
                          icon: app.icon,
                          subtitle: app.packageId,
                        ),
                    ],
                  ),
              ],
              selected: {
                for (final bucket in calendarActivityBuckets)
                  for (final packageId in settings.appsIn(bucket))
                    '$bucket\n$packageId',
              },
              onToggle: _toggleApp,
            ),
        ],
      ),
    );
  }
}

List<int> _with(List<int> base, int selected) {
  if (base.contains(selected)) return base;
  return [...base, selected]..sort();
}
