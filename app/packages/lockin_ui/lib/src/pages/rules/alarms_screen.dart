import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../type.dart';
import 'alarm_row.dart';

class AlarmsScreen extends StatelessWidget {
  const AlarmsScreen({
    super.key,
    this.alarms = const [],
    this.onBack,
    this.onAdd,
    this.onOpen,
    this.onEnabled,
    this.notice,
  });

  final List<AlarmRow> alarms;
  final VoidCallback? onBack;
  final VoidCallback? onAdd;
  final ValueChanged<String>? onOpen;
  final void Function(String id, bool enabled)? onEnabled;
  final String? notice;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final message = notice;
    return LockinScaffold(
      title: 'Alarms',
      onBack: onBack,
      body: LockinList(
        children: [
          if (message != null && message.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: message),
          Text(
            'Rings on an interval until the stop condition is met. Snooze is not a stop.',
            style: LockinType.body(palette),
          ),
          if (alarms.isEmpty)
            LockinCard(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 18),
              child: Text('No alarms yet.', style: LockinType.body(palette)),
            ),
          for (final alarm in alarms) _alarmCard(palette, alarm),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Add alarm',
              icon: Icons.add,
              kind: LockinButtonKind.secondary,
              onPressed: onAdd ?? () {},
            ),
          ),
        ],
      ),
    );
  }

  Widget _alarmCard(LockinPalette palette, AlarmRow alarm) {
    final split = _splitDetail(alarm.detail);
    final scheduleParts = [
      for (final part in split.$1.split(','))
        if (part.trim().isNotEmpty) part.trim(),
    ];
    return LockinCard(
      onTap: onOpen == null ? null : () => onOpen!(alarm.id),
      sideBar: alarm.enabled ? palette.accent : palette.line,
      padding: const EdgeInsets.fromLTRB(18, 14, 12, 14),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          IconBadge(
            icon: alarm.enabled
                ? Icons.alarm_on_rounded
                : Icons.alarm_off_rounded,
            tone: alarm.enabled ? LockinTone.accent : LockinTone.neutral,
            tinted: alarm.enabled,
            size: 38,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  alarm.title,
                  style: alarm.enabled
                      ? LockinType.title(palette)
                      : LockinType.title(palette)
                            .copyWith(color: palette.muted),
                ),
                const SizedBox(height: 6),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (var i = 0; i < scheduleParts.length; i++)
                      LockinPill(
                        label: scheduleParts[i],
                        icon: i == 0
                            ? Icons.repeat_rounded
                            : Icons.schedule_rounded,
                        tone: alarm.enabled
                            ? (i == 0 ? LockinTone.accent : LockinTone.info)
                            : LockinTone.neutral,
                      ),
                    if (!alarm.enabled)
                      const LockinPill(label: 'Off', tone: LockinTone.neutral),
                  ],
                ),
                if (split.$2.isNotEmpty) ...[
                  const SizedBox(height: 6),
                  Text(split.$2, style: LockinType.small(palette)),
                ],
              ],
            ),
          ),
          const SizedBox(width: 8),
          Column(
            children: [
              LockinSwitch(
                value: alarm.enabled,
                onChanged: onEnabled == null
                    ? null
                    : (value) => onEnabled!(alarm.id, value),
              ),
              const SizedBox(height: 4),
              Icon(Icons.chevron_right_rounded, color: palette.faint, size: 20),
            ],
          ),
        ],
      ),
    );
  }

  /// Splits "Every 5 minutes, 7:00 am to 8:00 am. Rings until..." into
  /// (schedule pill, remainder).
  static (String, String) _splitDetail(String detail) {
    final trimmed = detail.trim();
    final idx = trimmed.indexOf('. ');
    if (idx > 0) {
      return (trimmed.substring(0, idx), trimmed.substring(idx + 2).trim());
    }
    return (
      trimmed.endsWith('.')
          ? trimmed.substring(0, trimmed.length - 1)
          : trimmed,
      '',
    );
  }
}
