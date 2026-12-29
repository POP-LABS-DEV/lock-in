import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_card.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../section_label.dart';
import '../../../../type.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';

/// Card 3 of Basic Mode: 2-column Action Grid, real Redirect App/Surface picker,
/// clean Ring Alarm sound & interval sliders (no redundant tamper chrome),
/// slider-based Stay Blocked duration, Stop Media, Instead & Buddy.
class BasicActionCard extends StatelessWidget {
  const BasicActionCard({
    super.key,
    required this.model,
    required this.metadata,
    required this.intentionController,
    required this.onModelChanged,
    this.onPickAlarmTone,
  });

  final BasicRuleModel model;
  final RuleEditorMetadata metadata;
  final TextEditingController intentionController;
  final ValueChanged<BasicRuleModel> onModelChanged;
  final VoidCallback? onPickAlarmTone;

  static const _actions = <(BasicActionKind, String, String, IconData)>[
    (BasicActionKind.blockScreen, 'Block', 'Full-screen', Icons.block_rounded),
    (
      BasicActionKind.redirect,
      'Redirect',
      'Open app',
      Icons.turn_right_rounded,
    ),
    (
      BasicActionKind.ringAlarm,
      'Ring Alarm',
      'Audio tone',
      Icons.alarm_rounded,
    ),
    (
      BasicActionKind.mindfulPause,
      'Pause',
      'Countdown',
      Icons.self_improvement_rounded,
    ),
    (BasicActionKind.closeApp, 'Close', 'Dismiss app', Icons.close_rounded),
    (
      BasicActionKind.suspendApp,
      'Suspend',
      'Freeze icon',
      Icons.pause_circle_outline_rounded,
    ),
  ];

  static const _pauseStops = <int>[5, 10, 15, 20, 30, 45, 60, 90, 120];
  static const _repeatStops = <int>[1, 2, 3, 5, 10, 15, 20, 30, 60];
  static const _volumeStops = <int>[20, 40, 60, 75, 85, 100];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final isAlarm = model.action == BasicActionKind.ringAlarm;
    final isRedirect = model.action == BasicActionKind.redirect;
    final isPause = model.action == BasicActionKind.mindfulPause;
    final isBlockish =
        model.action == BasicActionKind.blockScreen ||
        model.action == BasicActionKind.closeApp ||
        model.action == BasicActionKind.suspendApp;

    return LockinCard(
      padding: const EdgeInsets.all(18),
      glow: p.danger,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const SectionLabel(text: 'Action & Punishment'),
          const SizedBox(height: 12),
          GridView.count(
            padding: EdgeInsets.zero,
            crossAxisCount: 2,
            shrinkWrap: true,
            physics: const NeverScrollableScrollPhysics(),
            mainAxisSpacing: 8,
            crossAxisSpacing: 8,
            childAspectRatio: 2.35,
            children: [
              for (final a in _actions)
                _ActionTile(
                  title: a.$2,
                  subtitle: a.$3,
                  icon: a.$4,
                  selected: model.action == a.$1,
                  onTap: () => onModelChanged(model.copyWith(action: a.$1)),
                ),
            ],
          ),
          if (isRedirect) ...[
            const SizedBox(height: 16),
            _RedirectDestinationPanel(
              model: model,
              metadata: metadata,
              onModelChanged: onModelChanged,
            ),
          ],
          if (isAlarm) ...[
            const SizedBox(height: 16),
            _AlarmAudioPanel(
              model: model,
              metadata: metadata,
              onModelChanged: onModelChanged,
            ),
          ],
          if (isPause) ...[
            const SizedBox(height: 16),
            CustomValueSlider(
              title: 'Countdown before opening',
              values: _pauseStops,
              selected: model.pauseSeconds,
              label: (s) => '${s}s',
              unit: 'sec',
              minCustom: 3,
              maxCustom: 300,
              onChanged: (sec) =>
                  onModelChanged(model.copyWith(pauseSeconds: sec)),
            ),
          ],
          if (isBlockish) ...[
            const SizedBox(height: 16),
            const _SubLabel('STAY BLOCKED'),
            const SizedBox(height: 8),
            PunishmentDurationPicker(
              duration: model.duration,
              onChanged: (d) => onModelChanged(model.copyWith(duration: d)),
            ),
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Stop media playback', style: LockinType.body(p)),
                      Text(
                        'Pause audio or video when this block fires',
                        style: LockinType.small(p),
                      ),
                    ],
                  ),
                ),
                LockinSwitch(
                  value: model.stopMedia,
                  onChanged: (v) =>
                      onModelChanged(model.copyWith(stopMedia: v)),
                ),
              ],
            ),
            if (model.stopMedia) ...[
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text('Abandon audio focus', style: LockinType.body(p)),
                        Text(
                          'Force-drop background audio focus (stronger)',
                          style: LockinType.small(p),
                        ),
                      ],
                    ),
                  ),
                  LockinSwitch(
                    value: model.abandonAudioFocus,
                    onChanged: (v) =>
                        onModelChanged(model.copyWith(abandonAudioFocus: v)),
                  ),
                ],
              ),
            ],
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Disable notifications', style: LockinType.body(p)),
                      Text(
                        'Silence and clear notifications from blocked targets',
                        style: LockinType.small(p),
                      ),
                    ],
                  ),
                ),
                LockinSwitch(
                  value: model.disableNotifications,
                  onChanged: (v) =>
                      onModelChanged(model.copyWith(disableNotifications: v)),
                ),
              ],
            ),
          ],
          const SizedBox(height: 16),
          Divider(color: p.line, height: 1),
          const SizedBox(height: 14),
          const _SubLabel('INSTEAD (OPTIONAL)'),
          const SizedBox(height: 6),
          TextField(
            controller: intentionController,
            style: LockinType.body(p),
            onChanged: (v) => onModelChanged(model.copyWith(intention: v)),
            decoration: InputDecoration(
              hintText: 'What you will do instead...',
              hintStyle: LockinType.body(p).copyWith(color: p.faint),
              filled: true,
              fillColor: p.surfaceHigh.withValues(alpha: 0.4),
              isDense: true,
              contentPadding: const EdgeInsets.symmetric(
                horizontal: 14,
                vertical: 12,
              ),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: BorderSide(color: p.line),
              ),
              enabledBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: BorderSide(color: p.line),
              ),
              focusedBorder: OutlineInputBorder(
                borderRadius: BorderRadius.circular(12),
                borderSide: BorderSide(color: p.accent),
              ),
            ),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Notify Buddy on Trigger',
                      style: LockinType.body(p)
                          .copyWith(fontWeight: FontWeight.w600),
                    ),
                    Text(
                      'Sends an accountability notice when this fires',
                      style: LockinType.small(p),
                    ),
                  ],
                ),
              ),
              LockinSwitch(
                value: model.notifyBuddy,
                onChanged: (v) =>
                    onModelChanged(model.copyWith(notifyBuddy: v)),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _RedirectDestinationPanel extends StatelessWidget {
  const _RedirectDestinationPanel({
    required this.model,
    required this.metadata,
    required this.onModelChanged,
  });

  final BasicRuleModel model;
  final RuleEditorMetadata metadata;
  final ValueChanged<BasicRuleModel> onModelChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final dest = model.redirectTarget;
    final igPack = metadata.socialPackFor('lock-in.extension.social.instagram');
    final targetingIg = model.targets.any(
      (t) =>
          t.extensionId == 'lock-in.extension.social.instagram' ||
          t.id == 'com.instagram.android',
    );

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.55),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(
          color: dest == null
              ? p.danger.withValues(alpha: 0.55)
              : p.accent.withValues(alpha: 0.55),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const _SubLabel('REDIRECT TO APP OR SCREEN'),
          const SizedBox(height: 10),
          Row(
            children: [
              if (dest?.iconBytes != null && dest!.iconBytes!.isNotEmpty)
                ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: Image.memory(
                    dest.iconBytes!,
                    width: 34,
                    height: 34,
                    fit: BoxFit.cover,
                  ),
                )
              else
                Container(
                  width: 34,
                  height: 34,
                  decoration: BoxDecoration(
                    color: (dest == null ? p.danger : p.accent).withValues(
                      alpha: 0.14,
                    ),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Icon(
                    Icons.turn_right_rounded,
                    size: 18,
                    color: dest == null ? p.danger : p.accent,
                  ),
                ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      dest != null ? dest.label : 'Choose a redirect app',
                      style: LockinType.body(p)
                          .copyWith(fontWeight: FontWeight.w700),
                    ),
                    Text(
                      dest != null
                          ? (dest.kind == 'surface'
                                ? 'In-app surface destination'
                                : 'Opens this app instead')
                          : 'Pick the app Lock-In launches when triggered',
                      style: LockinType.small(p),
                    ),
                  ],
                ),
              ),
              if (metadata.onPickRedirectApp != null)
                Material(
                  color: p.accent.withValues(alpha: 0.16),
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  child: InkWell(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    onTap: () async {
                      final picked = await metadata.onPickRedirectApp!(dest);
                      if (picked != null) {
                        onModelChanged(model.copyWith(redirectTarget: picked));
                      }
                    },
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 7,
                      ),
                      child: Text(
                        dest == null ? 'Pick App' : 'Change',
                        style: LockinType.small(p).copyWith(
                          color: p.accent,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          ),
          if (targetingIg &&
              igPack != null &&
              igPack.redirectChoices.isNotEmpty) ...[
            const SizedBox(height: 12),
            Text('Or stay inside Instagram:', style: LockinType.small(p)),
            const SizedBox(height: 6),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final c in igPack.redirectChoices)
                  LockinChip(
                    label: c.label,
                    dense: true,
                    selected: dest?.id == c.key && dest?.kind == 'surface',
                    onTap: () => onModelChanged(
                      model.copyWith(
                        redirectTarget: RedirectTarget(
                          id: c.key,
                          label: c.label,
                          kind: 'surface',
                          extensionId: igPack.extensionId,
                        ),
                      ),
                    ),
                  ),
                LockinChip(
                  label: 'Go back',
                  dense: true,
                  selected: dest?.id == 'back',
                  onTap: () => onModelChanged(
                    model.copyWith(
                      redirectTarget: RedirectTarget(
                        id: 'back',
                        label: 'Previous screen',
                        kind: 'back',
                        extensionId: igPack.extensionId,
                      ),
                    ),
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

class _AlarmAudioPanel extends StatelessWidget {
  const _AlarmAudioPanel({
    required this.model,
    required this.metadata,
    required this.onModelChanged,
  });

  final BasicRuleModel model;
  final RuleEditorMetadata metadata;
  final ValueChanged<BasicRuleModel> onModelChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final alarm = model.alarmConfig;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            const Expanded(child: _SubLabel('ALARM SOUND')),
            if (metadata.onManageAlarmSounds != null)
              GestureDetector(
                onTap: metadata.onManageAlarmSounds,
                child: Text(
                  'Upload sounds ›',
                  style: LockinType.small(p)
                      .copyWith(color: p.accent, fontWeight: FontWeight.w700),
                ),
              ),
          ],
        ),
        const SizedBox(height: 8),
        Container(
          decoration: BoxDecoration(
            color: p.surfaceHigh.withValues(alpha: 0.45),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: p.line),
          ),
          child: Column(
            children: [
              for (var i = 0; i < metadata.alarmSounds.length; i++) ...[
                if (i > 0) Divider(color: p.line, height: 1),
                InkWell(
                  onTap: () => onModelChanged(
                    model.copyWith(
                      alarmConfig: alarm.copyWith(
                        toneId: metadata.alarmSounds[i].id,
                        toneLabel: metadata.alarmSounds[i].name,
                      ),
                    ),
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 11,
                    ),
                    child: Row(
                      children: [
                        Icon(
                          Icons.music_note_rounded,
                          size: 17,
                          color: alarm.toneId == metadata.alarmSounds[i].id
                              ? p.accent
                              : p.muted,
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            metadata.alarmSounds[i].name,
                            style: LockinType.body(p).copyWith(
                              fontWeight:
                                  alarm.toneId == metadata.alarmSounds[i].id
                                  ? FontWeight.w700
                                  : FontWeight.w500,
                            ),
                          ),
                        ),
                        if (alarm.toneId == metadata.alarmSounds[i].id)
                          Icon(
                            Icons.check_circle_rounded,
                            size: 18,
                            color: p.accent,
                          ),
                      ],
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Alarm volume',
          values: BasicActionCard._volumeStops,
          selected: alarm.volumePercent,
          label: (v) => '$v%',
          unit: '%',
          minCustom: 10,
          maxCustom: 100,
          onChanged: (v) => onModelChanged(
            model.copyWith(alarmConfig: alarm.copyWith(volumePercent: v)),
          ),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Ring repeat interval',
          values: BasicActionCard._repeatStops,
          selected: alarm.repeatIntervalMinutes,
          label: formatMinutesShort,
          unit: 'min',
          minCustom: 1,
          maxCustom: 180,
          onChanged: (m) => onModelChanged(
            model.copyWith(
              alarmConfig: alarm.copyWith(repeatIntervalMinutes: m),
            ),
          ),
        ),
      ],
    );
  }
}

class _ActionTile extends StatelessWidget {
  const _ActionTile({
    required this.title,
    required this.subtitle,
    required this.icon,
    required this.selected,
    required this.onTap,
  });

  final String title;
  final String subtitle;
  final IconData icon;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: selected
          ? p.danger.withValues(alpha: 0.16)
          : p.surfaceHigh.withValues(alpha: 0.45),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(
          color: selected ? p.danger.withValues(alpha: 0.8) : p.line,
          width: selected ? 1.5 : 1,
        ),
      ),
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
          child: Row(
            children: [
              Container(
                width: 32,
                height: 32,
                decoration: BoxDecoration(
                  color: selected
                      ? p.danger.withValues(alpha: 0.2)
                      : p.background.withValues(alpha: 0.6),
                  borderRadius: BorderRadius.circular(9),
                ),
                child: Icon(
                  icon,
                  size: 17,
                  color: selected ? p.danger : p.muted,
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.center,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.body(p)
                          .copyWith(fontSize: 14, fontWeight: FontWeight.w700),
                    ),
                    Text(
                      subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(p).copyWith(fontSize: 11.5),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SubLabel extends StatelessWidget {
  const _SubLabel(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Text(
      text,
      style: LockinType.caption(p)
          .copyWith(fontSize: 11, letterSpacing: 1.0, color: p.muted),
    );
  }
}
