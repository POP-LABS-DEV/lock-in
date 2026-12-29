import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';
import 'flow_punish_extras.dart';

/// Full Punishment Block configurator for Advanced Flow Block Inspector.
class FlowNodePunishEditor extends StatefulWidget {
  const FlowNodePunishEditor({
    super.key,
    required this.node,
    required this.metadata,
    required this.onChanged,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final ValueChanged<FlowNode> onChanged;

  @override
  State<FlowNodePunishEditor> createState() => _FlowNodePunishEditorState();
}

class _FlowNodePunishEditorState extends State<FlowNodePunishEditor> {
  late final TextEditingController _intentionCtrl;

  @override
  void initState() {
    super.initState();
    _intentionCtrl = TextEditingController(text: widget.node.intention);
  }

  @override
  void didUpdateWidget(covariant FlowNodePunishEditor oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.node.id != widget.node.id) {
      _intentionCtrl.text = widget.node.intention;
    }
  }

  @override
  void dispose() {
    _intentionCtrl.dispose();
    super.dispose();
  }

  FlowNode get node => widget.node;
  RuleEditorMetadata get meta => widget.metadata;

  static const _actions = <(FlowNodeKind, String, IconData)>[
    (FlowNodeKind.blockScreen, 'Block', Icons.block_rounded),
    (FlowNodeKind.closeApp, 'Close', Icons.close_rounded),
    (FlowNodeKind.redirect, 'Redirect', Icons.turn_right_rounded),
    (FlowNodeKind.ringAlarm, 'Ring Alarm', Icons.alarm_rounded),
    (FlowNodeKind.mindfulPause, 'Pause', Icons.self_improvement_rounded),
    (FlowNodeKind.suspendApp, 'Suspend', Icons.pause_circle_outline_rounded),
    (FlowNodeKind.stopMedia, 'Stop Media', Icons.music_off_rounded),
    (FlowNodeKind.hideSurface, 'Hide Surface', Icons.visibility_off_outlined),
    (FlowNodeKind.whyPrompt, 'Why Prompt', Icons.edit_note_rounded),
    (FlowNodeKind.timedDelay, 'Timed Delay', Icons.hourglass_top_rounded),
    (FlowNodeKind.displayFilter, 'Display Filter', Icons.contrast_rounded),
    (FlowNodeKind.periodicPing, 'Ping', Icons.notifications_active_outlined),
    (FlowNodeKind.notifyBuddy, 'Notify Buddy', Icons.people_outline_rounded),
  ];

  String _summarize(FlowNode n) {
    if (n.kind == FlowNodeKind.ringAlarm) {
      return '${n.alarmConfig?.toneLabel ?? 'Morning Bell'} · ${n.duration.shortLabel}';
    }
    if (n.kind == FlowNodeKind.redirect) {
      final dest = n.redirectTarget?.label ?? 'Pick app';
      return 'To $dest · ${n.duration.shortLabel}';
    }
    if (n.kind == FlowNodeKind.whyPrompt) {
      return 'Min ${(n.params['minChars'] as int?) ?? 15} chars';
    }
    if (n.kind == FlowNodeKind.timedDelay) {
      return '${(n.params['delaySeconds'] as int?) ?? 15}s delay';
    }
    if (n.kind == FlowNodeKind.displayFilter) {
      final parts = <String>[
        if ((n.params['grayscale'] as bool?) ?? true) 'Grayscale',
        if (((n.params['dimPercent'] as int?) ?? 0) > 0)
          'Dim ${n.params['dimPercent']}%',
        if (n.params['muteNotifications'] == true) 'Mute',
      ];
      return parts.isEmpty ? 'Display filter' : parts.join(' · ');
    }
    if (n.kind == FlowNodeKind.periodicPing) {
      return 'Every ${(n.params['pingIntervalMinutes'] as int?) ?? 5}m';
    }
    final scope = n.matchDetectedTargets
        ? 'Detected items'
        : (n.targets.isEmpty ? 'No targets' : n.targets.join(', '));
    return '$scope · ${n.duration.shortLabel}';
  }

  void _emit(FlowNode next) {
    widget.onChanged(next.copyWith(summary: _summarize(next)));
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final isAlarm = node.kind == FlowNodeKind.ringAlarm;
    final isRedirect = node.kind == FlowNodeKind.redirect;
    final isPause = node.kind == FlowNodeKind.mindfulPause;
    final targetItems = targetMetaFromParams(
      node.params,
      fallbackLabels: node.targets,
    );
    final igPack = meta.socialPackFor('lock-in.extension.social.instagram');

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _Label('PUNISHMENT ACTION'),
        const SizedBox(height: 8),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final a in _actions)
              _ActionChoiceTile(
                label: a.$2,
                icon: a.$3,
                selected: node.kind == a.$1,
                onTap: () {
                  final nextTitle = switch (a.$1) {
                    FlowNodeKind.blockScreen => 'Block Apps',
                    FlowNodeKind.redirect => 'Redirect',
                    FlowNodeKind.ringAlarm => 'Ring Alarm',
                    FlowNodeKind.mindfulPause => 'Mindful Pause',
                    FlowNodeKind.closeApp => 'Close App',
                    FlowNodeKind.suspendApp => 'Suspend App',
                    FlowNodeKind.stopMedia => 'Stop Media',
                    FlowNodeKind.hideSurface => 'Hide Surface',
                    FlowNodeKind.whyPrompt => 'Why Prompt',
                    FlowNodeKind.timedDelay => 'Timed Delay',
                    FlowNodeKind.displayFilter => 'Display Filter',
                    FlowNodeKind.periodicPing => 'Periodic Ping',
                    FlowNodeKind.notifyBuddy => 'Notify Buddy',
                    _ => node.title,
                  };
                  _emit(
                    node.copyWith(
                      kind: a.$1,
                      title: nextTitle,
                      alarmConfig: a.$1 == FlowNodeKind.ringAlarm
                          ? (node.alarmConfig ??
                                AlarmAudioConfig(
                                  isProtected: meta.protectionLocked,
                                ))
                          : node.alarmConfig,
                    ),
                  );
                },
              ),
          ],
        ),
        if (!isAlarm) ...[
          const SizedBox(height: 18),
          _Label('TARGET SCOPE'),
          const SizedBox(height: 8),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            decoration: BoxDecoration(
              color: p.surfaceHigh.withValues(alpha: 0.45),
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: p.line),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Match Detected Targets', style: LockinType.body(p)),
                      Text(
                        'Punish the exact app/site that triggered upstream',
                        style: LockinType.small(p),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                LockinSwitch(
                  key: const Key('inspector-match-detected'),
                  value: node.matchDetectedTargets,
                  onChanged: (v) =>
                      _emit(node.copyWith(matchDetectedTargets: v)),
                ),
              ],
            ),
          ),
          if (!node.matchDetectedTargets) ...[
            const SizedBox(height: 10),
            if (node.targets.isNotEmpty) ...[
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (var i = 0; i < node.targets.length; i++)
                    Container(
                      padding: const EdgeInsets.fromLTRB(12, 6, 6, 6),
                      decoration: BoxDecoration(
                        color: p.surfaceHigh.withValues(alpha: 0.7),
                        borderRadius: BorderRadius.circular(LockinRadius.pill),
                        border: Border.all(color: p.line),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            node.targets[i],
                            style: LockinType.small(p).copyWith(color: p.text),
                          ),
                          const SizedBox(width: 4),
                          InkWell(
                            onTap: () {
                              final next = [...targetItems]..removeAt(i);
                              _emit(
                                node.copyWith(
                                  targets: [for (final t in next) t.label],
                                  params: {
                                    ...node.params,
                                    ...targetMetaParams(next),
                                  },
                                ),
                              );
                            },
                            child: Icon(
                              Icons.close_rounded,
                              size: 14,
                              color: p.muted,
                            ),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
              const SizedBox(height: 10),
            ],
            if (meta.onPickTargets != null)
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: node.targets.isEmpty
                      ? 'Pick Apps or Sites to Punish'
                      : 'Edit Punished Targets (${node.targets.length})',
                  kind: LockinButtonKind.secondary,
                  onPressed: () async {
                    final picked = await meta.onPickTargets!(targetItems);
                    if (picked == null) return;
                    _emit(
                      node.copyWith(
                        targets: [for (final t in picked) t.label],
                        params: {...node.params, ...targetMetaParams(picked)},
                      ),
                    );
                  },
                ),
              ),
          ],
        ],
        if (isRedirect) ...[
          const SizedBox(height: 18),
          _Label('REDIRECT DESTINATION'),
          const SizedBox(height: 8),
          Container(
            padding: const EdgeInsets.all(14),
            decoration: BoxDecoration(
              color: p.surfaceHigh.withValues(alpha: 0.55),
              borderRadius: BorderRadius.circular(14),
              border: Border.all(
                color: node.redirectTarget == null
                    ? p.danger.withValues(alpha: 0.55)
                    : p.accent.withValues(alpha: 0.5),
              ),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(
                      Icons.turn_right_rounded,
                      size: 18,
                      color: node.redirectTarget == null ? p.danger : p.accent,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        node.redirectTarget != null
                            ? node.redirectTarget!.label
                            : 'No destination app selected',
                        style: LockinType.body(p)
                            .copyWith(fontWeight: FontWeight.w700),
                      ),
                    ),
                    if (meta.onPickRedirectApp != null)
                      TextButton(
                        onPressed: () async {
                          final picked = await meta.onPickRedirectApp!(
                            node.redirectTarget,
                          );
                          if (picked != null) {
                            _emit(node.copyWith(redirectTarget: picked));
                          }
                        },
                        child: Text(
                          node.redirectTarget == null ? 'Pick App' : 'Change',
                          style: LockinType.small(p).copyWith(
                            color: p.accent,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                  ],
                ),
                if (igPack != null && igPack.redirectChoices.isNotEmpty) ...[
                  const SizedBox(height: 10),
                  Text('Or Instagram surface:', style: LockinType.small(p)),
                  const SizedBox(height: 6),
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final c in igPack.redirectChoices)
                        LockinChip(
                          label: c.label,
                          dense: true,
                          selected:
                              node.redirectTarget?.id == c.key &&
                              node.redirectTarget?.kind == 'surface',
                          onTap: () => _emit(
                            node.copyWith(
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
                        selected: node.redirectTarget?.id == 'back',
                        onTap: () => _emit(
                          node.copyWith(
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
          ),
        ],
        if (isAlarm) ...[
          const SizedBox(height: 18),
          _buildAlarmAudioCard(context),
        ],
        if (isPause) ...[
          const SizedBox(height: 18),
          _Label('PAUSE COUNTDOWN'),
          const SizedBox(height: 8),
          CustomValueSlider(
            title: 'Countdown length',
            values: const [5, 10, 15, 20, 30, 45, 60, 90, 120],
            selected: (node.params['pauseSeconds'] as int?) ?? 15,
            label: (s) => '${s}s',
            unit: 'sec',
            minCustom: 3,
            maxCustom: 300,
            onChanged: (s) => _emit(
              node.copyWith(params: {...node.params, 'pauseSeconds': s}),
            ),
          ),
        ],
        if (node.kind == FlowNodeKind.whyPrompt ||
            node.kind == FlowNodeKind.timedDelay ||
            node.kind == FlowNodeKind.displayFilter ||
            node.kind == FlowNodeKind.periodicPing) ...[
          const SizedBox(height: 18),
          FlowPunishActionParams(node: node, onEmit: _emit),
        ],
        const SizedBox(height: 18),
        _Label('ACTIVE DURATION'),
        const SizedBox(height: 8),
        PunishmentDurationPicker(
          duration: node.duration,
          allowDays: true,
          allowUntilCleared: true,
          onChanged: (d) => _emit(node.copyWith(duration: d)),
        ),
        if (node.duration.kind == PunishmentDurationKind.untilCleared ||
            isAlarm) ...[
          const SizedBox(height: 14),
          FlowClearConditionPicker(node: node, metadata: meta, onEmit: _emit),
        ],
        if (node.kind == FlowNodeKind.blockScreen ||
            node.kind == FlowNodeKind.closeApp ||
            node.kind == FlowNodeKind.suspendApp ||
            node.kind == FlowNodeKind.stopMedia) ...[
          const SizedBox(height: 16),
          Row(
            children: [
              Expanded(
                child: Text('Stop media playback', style: LockinType.body(p)),
              ),
              LockinSwitch(
                value: node.kind == FlowNodeKind.stopMedia || node.stopMedia,
                onChanged: node.kind == FlowNodeKind.stopMedia
                    ? null
                    : (v) => _emit(node.copyWith(stopMedia: v)),
              ),
            ],
          ),
          if (node.stopMedia || node.kind == FlowNodeKind.stopMedia) ...[
            const SizedBox(height: 8),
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
                  value: node.abandonAudioFocus,
                  onChanged: (v) => _emit(node.copyWith(abandonAudioFocus: v)),
                ),
              ],
            ),
          ],
          if (node.kind != FlowNodeKind.stopMedia) ...[
            const SizedBox(height: 12),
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
                  value: node.disableNotifications,
                  onChanged: (v) =>
                      _emit(node.copyWith(disableNotifications: v)),
                ),
              ],
            ),
          ],
        ],
        const SizedBox(height: 16),
        FlowEscalationStepsEditor(node: node, onEmit: _emit),
        const SizedBox(height: 14),
        Row(
          children: [
            Expanded(
              child: Text('Notify Buddy on Trigger', style: LockinType.body(p)),
            ),
            LockinSwitch(
              value: node.notifyBuddy,
              onChanged: (v) => _emit(node.copyWith(notifyBuddy: v)),
            ),
          ],
        ),
        const SizedBox(height: 14),
        _Label('INSTEAD (OPTIONAL)'),
        const SizedBox(height: 6),
        TextField(
          controller: _intentionCtrl,
          style: LockinType.body(p),
          onChanged: (v) => _emit(node.copyWith(intention: v)),
          decoration: InputDecoration(
            hintText: 'What you will do instead...',
            hintStyle: LockinType.body(p).copyWith(color: p.faint),
            filled: true,
            fillColor: p.surfaceHigh.withValues(alpha: 0.45),
            isDense: true,
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(12),
              borderSide: BorderSide(color: p.line),
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildAlarmAudioCard(BuildContext context) {
    final p = LockinPalette.of(context);
    final alarm =
        node.alarmConfig ??
        AlarmAudioConfig(isProtected: meta.protectionLocked);
    final locked = meta.protectionLocked;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            const Expanded(child: _Label('ALARM SOUND')),
            if (meta.onManageAlarmSounds != null)
              GestureDetector(
                onTap: meta.onManageAlarmSounds,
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
              for (var i = 0; i < meta.alarmSounds.length; i++) ...[
                if (i > 0) Divider(height: 1, color: p.line),
                InkWell(
                  borderRadius: BorderRadius.vertical(
                    top: i == 0 ? const Radius.circular(13) : Radius.zero,
                    bottom: i == meta.alarmSounds.length - 1
                        ? const Radius.circular(13)
                        : Radius.zero,
                  ),
                  onTap: locked
                      ? null
                      : () => _emit(
                          node.copyWith(
                            alarmConfig: alarm.copyWith(
                              toneId: meta.alarmSounds[i].id,
                              toneLabel: meta.alarmSounds[i].name,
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
                          alarm.toneId == meta.alarmSounds[i].id
                              ? Icons.radio_button_checked_rounded
                              : Icons.radio_button_off_rounded,
                          size: 18,
                          color: alarm.toneId == meta.alarmSounds[i].id
                              ? p.accent
                              : p.faint,
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            meta.alarmSounds[i].name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.body(p).copyWith(
                              fontWeight: alarm.toneId == meta.alarmSounds[i].id
                                  ? FontWeight.w700
                                  : FontWeight.w400,
                            ),
                          ),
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
          values: const [25, 40, 50, 60, 70, 80, 90, 100],
          selected: alarm.volumePercent,
          label: (v) => '$v%',
          unit: '%',
          minCustom: 10,
          maxCustom: 100,
          enabled: !locked,
          onChanged: (v) => _emit(
            node.copyWith(alarmConfig: alarm.copyWith(volumePercent: v)),
          ),
        ),
        const SizedBox(height: 12),
        CustomValueSlider(
          title: 'Repeat interval',
          values: const [1, 2, 3, 5, 10, 15, 20, 30, 60],
          selected: alarm.repeatIntervalMinutes,
          label: (m) => '${m}m',
          unit: 'min',
          minCustom: 1,
          maxCustom: 180,
          onChanged: (m) => _emit(
            node.copyWith(
              alarmConfig: alarm.copyWith(repeatIntervalMinutes: m),
            ),
          ),
        ),
      ],
    );
  }
}

class _Label extends StatelessWidget {
  const _Label(this.text);
  final String text;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Text(
      text,
      style: LockinType.caption(p)
          .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
    );
  }
}

class _ActionChoiceTile extends StatelessWidget {
  const _ActionChoiceTile({
    required this.label,
    required this.icon,
    required this.selected,
    required this.onTap,
  });

  final String label;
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
        borderRadius: BorderRadius.circular(12),
        side: BorderSide(
          color: selected ? p.danger.withValues(alpha: 0.75) : p.line,
          width: selected ? 1.4 : 1,
        ),
      ),
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, size: 15, color: selected ? p.danger : p.muted),
              const SizedBox(width: 6),
              Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.small(p).copyWith(
                  color: selected ? p.text : p.muted,
                  fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
