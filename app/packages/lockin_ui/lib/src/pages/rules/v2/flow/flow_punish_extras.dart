import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';

/// Action-specific controls for `whyPrompt`, `timedDelay`, `displayFilter`, and `periodicPing`.
class FlowPunishActionParams extends StatelessWidget {
  const FlowPunishActionParams({
    super.key,
    required this.node,
    required this.onEmit,
  });

  final FlowNode node;
  final ValueChanged<FlowNode> onEmit;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    switch (node.kind) {
      case FlowNodeKind.whyPrompt:
        final minChars = ((node.params['minChars'] as int?) ?? 15).clamp(
          1,
          200,
        );
        return CustomValueSlider(
          title: 'Minimum reason length',
          values: const [5, 10, 15, 25, 40, 60, 100],
          selected: minChars,
          label: (c) => '$c chars',
          unit: 'chars',
          minCustom: 1,
          maxCustom: 300,
          onChanged: (c) =>
              onEmit(node.copyWith(params: {...node.params, 'minChars': c})),
        );
      case FlowNodeKind.timedDelay:
        final delaySec = ((node.params['delaySeconds'] as int?) ?? 15).clamp(
          3,
          300,
        );
        final leave = (node.params['leavePolicy'] as String?) ?? 'restart';
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            CustomValueSlider(
              title: 'Wait before opening',
              values: const [5, 10, 15, 20, 30, 45, 60, 90, 120],
              selected: delaySec,
              label: (s) => '${s}s',
              unit: 'sec',
              minCustom: 3,
              maxCustom: 300,
              onChanged: (s) => onEmit(
                node.copyWith(params: {...node.params, 'delaySeconds': s}),
              ),
            ),
            const SizedBox(height: 12),
            Text(
              'IF YOU LEAVE EARLY',
              style: LockinType.caption(p)
                  .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              children: [
                LockinChip(
                  label: 'Restart timer',
                  selected: leave != 'keep',
                  onTap: () => onEmit(
                    node.copyWith(
                      params: {...node.params, 'leavePolicy': 'restart'},
                    ),
                  ),
                ),
                LockinChip(
                  label: 'Keep progress',
                  selected: leave == 'keep',
                  onTap: () => onEmit(
                    node.copyWith(
                      params: {...node.params, 'leavePolicy': 'keep'},
                    ),
                  ),
                ),
              ],
            ),
          ],
        );
      case FlowNodeKind.displayFilter:
        final grayscale = (node.params['grayscale'] as bool?) ?? true;
        final mute = (node.params['muteNotifications'] as bool?) ?? false;
        final dim = ((node.params['dimPercent'] as int?) ?? 0).clamp(0, 90);
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text('Grayscale screen', style: LockinType.body(p)),
                ),
                LockinSwitch(
                  value: grayscale,
                  onChanged: (v) => onEmit(
                    node.copyWith(params: {...node.params, 'grayscale': v}),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Row(
              children: [
                Expanded(
                  child: Text('Mute notifications', style: LockinType.body(p)),
                ),
                LockinSwitch(
                  value: mute,
                  onChanged: (v) => onEmit(
                    node.copyWith(
                      params: {...node.params, 'muteNotifications': v},
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            CustomValueSlider(
              title: 'Dim screen',
              values: const [0, 15, 30, 50, 70, 85],
              selected: dim,
              label: (d) => d == 0 ? 'Off' : '$d%',
              unit: '%',
              minCustom: 0,
              maxCustom: 90,
              onChanged: (d) => onEmit(
                node.copyWith(params: {...node.params, 'dimPercent': d}),
              ),
            ),
          ],
        );
      case FlowNodeKind.periodicPing:
        final interval = ((node.params['pingIntervalMinutes'] as int?) ?? 5)
            .clamp(1, 120);
        final vibrate = (node.params['pingVibrate'] as bool?) ?? true;
        final sound = (node.params['pingSound'] as bool?) ?? false;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            CustomValueSlider(
              title: 'Nudge every',
              values: const [1, 2, 5, 10, 15, 20, 30, 60],
              selected: interval,
              label: formatMinutesShort,
              unit: 'min',
              minCustom: 1,
              maxCustom: 180,
              onChanged: (m) => onEmit(
                node.copyWith(
                  params: {...node.params, 'pingIntervalMinutes': m},
                ),
              ),
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(child: Text('Vibrate', style: LockinType.body(p))),
                LockinSwitch(
                  value: vibrate,
                  onChanged: (v) => onEmit(
                    node.copyWith(params: {...node.params, 'pingVibrate': v}),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Row(
              children: [
                Expanded(child: Text('Play sound', style: LockinType.body(p))),
                LockinSwitch(
                  value: sound,
                  onChanged: (v) => onEmit(
                    node.copyWith(params: {...node.params, 'pingSound': v}),
                  ),
                ),
              ],
            ),
          ],
        );
      default:
        return const SizedBox.shrink();
    }
  }
}

/// Inline Clear Condition picker for `PunishmentBranch.clear_gate` / `AlarmAction.stop`.
class FlowClearConditionPicker extends StatelessWidget {
  const FlowClearConditionPicker({
    super.key,
    required this.node,
    required this.metadata,
    required this.onEmit,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final ValueChanged<FlowNode> onEmit;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final raw = node.params['clearGate'] as Map?;
    final selectedExt = (raw?['extensionId'] as String?) ?? '';
    final selectedSig = (raw?['signalId'] as String?) ?? '';
    final selectedOp = (raw?['op'] as String?) ?? 'eq';
    final selectedVal = raw?['value'];
    final signals = metadata.availableSignals;

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'CLEAR CONDITION (EARLY UNLOCK)',
                  style: LockinType.caption(
                    p,
                  ).copyWith(fontSize: 11, letterSpacing: 1.0, color: p.muted),
                ),
              ),
              if (selectedSig.isNotEmpty)
                InkWell(
                  onTap: () {
                    final next = {...node.params}..remove('clearGate');
                    onEmit(node.copyWith(params: next));
                  },
                  child: Text(
                    'Clear',
                    style: LockinType.small(p).copyWith(color: p.danger),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            selectedSig.isEmpty
                ? 'Choose a signal that ends this punishment once met, or connect a Clear wire on the canvas.'
                : 'Clears when $selectedSig $selectedOp $selectedVal',
            style: LockinType.small(p),
          ),
          if (signals.isNotEmpty) ...[
            const SizedBox(height: 10),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final s in signals.where(
                  (s) => s.valueType == 'bool' || s.valueType == 'int',
                ))
                  LockinChip(
                    label: '${s.extensionName}: ${s.displayName}',
                    dense: true,
                    selected:
                        s.extensionId == selectedExt &&
                        s.signalId == selectedSig,
                    onTap: () {
                      final defOp = s.valueType == 'bool' ? 'eq' : 'ge';
                      final defVal = s.valueType == 'bool' ? true : 1;
                      onEmit(
                        node.copyWith(
                          params: {
                            ...node.params,
                            'clearGate': {
                              'extensionId': s.extensionId,
                              'signalId': s.signalId,
                              'valueType': s.valueType,
                              'op': defOp,
                              'value': defVal,
                            },
                          },
                        ),
                      );
                    },
                  ),
              ],
            ),
            if (selectedSig.isNotEmpty &&
                (raw?['valueType'] as String?) == 'int') ...[
              const SizedBox(height: 10),
              CustomValueSlider(
                title: 'Clear threshold ($selectedSig ≥)',
                values: const [1, 5, 10, 30, 60, 100, 120, 140],
                selected: (selectedVal is int) ? selectedVal : 1,
                label: (v) => '$v',
                unit: '',
                minCustom: 0,
                maxCustom: 10000,
                onChanged: (v) => onEmit(
                  node.copyWith(
                    params: {
                      ...node.params,
                      'clearGate': {...?raw, 'op': 'ge', 'value': v},
                    },
                  ),
                ),
              ),
            ],
          ],
        ],
      ),
    );
  }
}

/// Multi-step ResponseLadder escalation builder attached to a Punishment node.
class FlowEscalationStepsEditor extends StatelessWidget {
  const FlowEscalationStepsEditor({
    super.key,
    required this.node,
    required this.onEmit,
  });

  final FlowNode node;
  final ValueChanged<FlowNode> onEmit;

  static const _stepActions = <(String, String)>[
    ('warn', 'Warn'),
    ('reflect', 'Pause (15s)'),
    ('whyPrompt', 'Why Prompt'),
    ('block', 'Block'),
    ('close', 'Close App'),
    ('suspend', 'Suspend'),
  ];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final raw = (node.params['escalationSteps'] as List?) ?? const [];
    final steps = [
      for (final item in raw)
        if (item is Map) Map<String, Object?>.from(item),
    ];

    void save(List<Map<String, Object?>> next) {
      onEmit(node.copyWith(params: {...node.params, 'escalationSteps': next}));
    }

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'ESCALATION LADDER (OPTIONAL)',
            style: LockinType.caption(p)
                .copyWith(fontSize: 11, letterSpacing: 1.0, color: p.muted),
          ),
          const SizedBox(height: 4),
          Text(
            'Escalate to stricter actions as repeated attempts add up.',
            style: LockinType.small(p),
          ),
          const SizedBox(height: 10),
          for (var i = 0; i < steps.length; i++) ...[
            if (i > 0) const SizedBox(height: 10),
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: p.background.withValues(alpha: 0.65),
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: p.line),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Text(
                        'From attempt #${steps[i]['fromAttempt'] ?? (i + 2)}',
                        style: LockinType.small(p).copyWith(
                          color: p.accent,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const Spacer(),
                      IconButton(
                        onPressed: () {
                          final cur = (steps[i]['fromAttempt'] as int?) ?? 2;
                          if (cur <= 2) return;
                          final next = [...steps];
                          next[i] = {...next[i], 'fromAttempt': cur - 1};
                          save(next);
                        },
                        icon: const Icon(Icons.remove_circle_outline, size: 18),
                        constraints: const BoxConstraints.tightFor(
                          width: 28,
                          height: 28,
                        ),
                        padding: EdgeInsets.zero,
                      ),
                      IconButton(
                        onPressed: () {
                          final cur = (steps[i]['fromAttempt'] as int?) ?? 2;
                          final next = [...steps];
                          next[i] = {...next[i], 'fromAttempt': cur + 1};
                          save(next);
                        },
                        icon: const Icon(Icons.add_circle_outline, size: 18),
                        constraints: const BoxConstraints.tightFor(
                          width: 28,
                          height: 28,
                        ),
                        padding: EdgeInsets.zero,
                      ),
                      IconButton(
                        onPressed: () => save([...steps]..removeAt(i)),
                        icon: Icon(
                          Icons.close_rounded,
                          size: 18,
                          color: p.muted,
                        ),
                        constraints: const BoxConstraints.tightFor(
                          width: 28,
                          height: 28,
                        ),
                        padding: EdgeInsets.zero,
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final act in _stepActions)
                        LockinChip(
                          label: act.$2,
                          dense: true,
                          selected: (steps[i]['action'] ?? 'block') == act.$1,
                          onTap: () {
                            final next = [...steps];
                            next[i] = {...next[i], 'action': act.$1};
                            save(next);
                          },
                        ),
                    ],
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 10),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: '+ Add Escalation Step',
              kind: LockinButtonKind.secondary,
              onPressed: () {
                final nextAttempt = steps.isEmpty
                    ? 2
                    : (((steps.last['fromAttempt'] as int?) ?? 2) + 1);
                save([
                  ...steps,
                  {
                    'fromAttempt': nextAttempt,
                    'action': 'block',
                    'lockoutMinutes': 30,
                  },
                ]);
              },
            ),
          ),
        ],
      ),
    );
  }
}
