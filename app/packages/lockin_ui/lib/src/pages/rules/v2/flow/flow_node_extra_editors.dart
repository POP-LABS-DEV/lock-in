import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';

/// Inspector for `FlowNodeKind.profile` (ProfileGate).
class FlowProfileEditor extends StatelessWidget {
  const FlowProfileEditor({
    super.key,
    required this.node,
    required this.metadata,
    required this.onChanged,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final ValueChanged<FlowNode> onChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final selectedId = (node.params['profileId'] as String?) ?? '';
    final profiles = metadata.profiles;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'ACTIVE PROFILE',
          style: LockinType.caption(p)
              .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
        ),
        const SizedBox(height: 8),
        if (profiles.isEmpty)
          Text(
            'No profiles created yet. Add one under Rules → Profiles.',
            style: LockinType.small(p),
          )
        else
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final entry in profiles.entries)
                LockinChip(
                  label: entry.value,
                  selected: selectedId == entry.key,
                  onTap: () => onChanged(
                    node.copyWith(
                      params: {...node.params, 'profileId': entry.key},
                      summary: 'Profile: ${entry.value}',
                    ),
                  ),
                ),
            ],
          ),
        const SizedBox(height: 8),
        Text(
          'Matches while the selected profile is active. Combine with NOT or ANY for complex profile logic.',
          style: LockinType.small(p),
        ),
      ],
    );
  }
}

/// Inspector for `FlowNodeKind.repeatHits` (ResponseLadder attempt gating).
class FlowRepeatHitsEditor extends StatelessWidget {
  const FlowRepeatHitsEditor({
    super.key,
    required this.node,
    required this.onChanged,
  });

  final FlowNode node;
  final ValueChanged<FlowNode> onChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final fromAttempt = ((node.params['fromAttempt'] as int?) ?? 2).clamp(
      1,
      50,
    );
    final reset = (node.params['reset'] as String?) ?? 'day';
    final resetMinutes = ((node.params['resetMinutes'] as int?) ?? 60).clamp(
      5,
      1440,
    );
    final scope = (node.params['countScope'] as String?) ?? 'perFlow';

    void emit(int att, String rst, int rstMin, String scp) {
      final resetLabel = switch (rst) {
        'rolling' => '${formatMinutesShort(rstMin)} rolling',
        'never' => 'never resets',
        _ => 'resets daily',
      };
      onChanged(
        node.copyWith(
          params: {
            ...node.params,
            'fromAttempt': att,
            'reset': rst,
            'resetMinutes': rstMin,
            'countScope': scp,
          },
          summary: 'Attempt ≥ $att · $resetLabel',
        ),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        CustomValueSlider(
          title: 'Trigger starting at attempt',
          values: const [1, 2, 3, 4, 5, 7, 10, 15, 20],
          selected: fromAttempt,
          label: (v) => '#$v',
          unit: 'attempts',
          minCustom: 1,
          maxCustom: 100,
          onChanged: (v) => emit(v, reset, resetMinutes, scope),
        ),
        const SizedBox(height: 14),
        Text(
          'COUNTER RESET',
          style: LockinType.caption(p)
              .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final opt in const [
              ('day', 'Daily'),
              ('rolling', 'Rolling window'),
              ('never', 'Never'),
            ])
              LockinChip(
                label: opt.$2,
                selected: reset == opt.$1,
                onTap: () => emit(fromAttempt, opt.$1, resetMinutes, scope),
              ),
          ],
        ),
        if (reset == 'rolling') ...[
          const SizedBox(height: 12),
          CustomValueSlider(
            title: 'Rolling reset window',
            values: const [15, 30, 60, 120, 240, 360, 720],
            selected: resetMinutes,
            label: formatMinutesShort,
            unit: 'min',
            minCustom: 5,
            maxCustom: 1440,
            onChanged: (v) => emit(fromAttempt, reset, v, scope),
          ),
        ],
        const SizedBox(height: 14),
        Text(
          'COUNT SCOPE',
          style: LockinType.caption(p)
              .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            LockinChip(
              label: 'Whole flow',
              selected: scope != 'perTarget',
              onTap: () => emit(fromAttempt, reset, resetMinutes, 'perFlow'),
            ),
            LockinChip(
              label: 'Per app / target',
              selected: scope == 'perTarget',
              onTap: () => emit(fromAttempt, reset, resetMinutes, 'perTarget'),
            ),
          ],
        ),
      ],
    );
  }
}

/// Generic signal inspector for `FlowNodeKind.extensionSignal`, exposing every
/// live signal declared by installed extensions in the bundle manifest.
class FlowExtensionSignalEditor extends StatefulWidget {
  const FlowExtensionSignalEditor({
    super.key,
    required this.node,
    required this.metadata,
    required this.onChanged,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final ValueChanged<FlowNode> onChanged;

  @override
  State<FlowExtensionSignalEditor> createState() =>
      _FlowExtensionSignalEditorState();
}

class _FlowExtensionSignalEditorState extends State<FlowExtensionSignalEditor> {
  late final TextEditingController _valCtrl;
  late final TextEditingController _keyCtrl;

  @override
  void initState() {
    super.initState();
    _valCtrl = TextEditingController(
      text: '${widget.node.params['value'] ?? ''}',
    );
    _keyCtrl = TextEditingController(
      text: (widget.node.params['key'] as String?) ?? '',
    );
  }

  @override
  void didUpdateWidget(covariant FlowExtensionSignalEditor oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.node.id != widget.node.id) {
      _valCtrl.text = '${widget.node.params['value'] ?? ''}';
      _keyCtrl.text = (widget.node.params['key'] as String?) ?? '';
    }
  }

  @override
  void dispose() {
    _valCtrl.dispose();
    _keyCtrl.dispose();
    super.dispose();
  }

  static const _opLabels = <String, String>{
    'eq': '=',
    'ne': '≠',
    'lt': '<',
    'le': '≤',
    'gt': '>',
    'ge': '≥',
  };

  void _emit({
    required String extId,
    required String extName,
    required String sigId,
    required String sigLabel,
    required String valueType,
    required String op,
    required Object value,
    required String key,
    required bool failClosed,
  }) {
    final opSym = _opLabels[op] ?? op;
    final keyNote = key.isNotEmpty ? '[$key] ' : '';
    widget.onChanged(
      widget.node.copyWith(
        extensionId: extId.isEmpty ? null : extId,
        extensionLabel: extName.isEmpty ? null : extName,
        title: sigLabel.isEmpty ? 'Extension Signal' : sigLabel,
        summary: sigId.isEmpty
            ? 'Pick an extension signal'
            : '$keyNote$sigId $opSym $value',
        params: {
          ...widget.node.params,
          'extensionId': extId,
          'extensionName': extName,
          'signalId': sigId,
          'signalLabel': sigLabel,
          'valueType': valueType,
          'op': op,
          'value': value,
          'key': key,
          'failClosed': failClosed,
        },
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final signals = widget.metadata.availableSignals;
    final extId = (widget.node.params['extensionId'] as String?) ?? '';
    final extName = (widget.node.params['extensionName'] as String?) ?? '';
    final sigId = (widget.node.params['signalId'] as String?) ?? '';
    final sigLabel = (widget.node.params['signalLabel'] as String?) ?? '';
    final valueType = (widget.node.params['valueType'] as String?) ?? 'bool';
    final op = (widget.node.params['op'] as String?) ?? 'eq';
    final rawValue = widget.node.params['value'];
    final key = (widget.node.params['key'] as String?) ?? '';
    final failClosed = (widget.node.params['failClosed'] as bool?) ?? false;

    final selectedSpec = signals
        .where((s) => s.extensionId == extId && s.signalId == sigId)
        .firstOrNull;
    final ops = selectedSpec != null && selectedSpec.operators.isNotEmpty
        ? selectedSpec.operators
        : (valueType == 'bool' || valueType == 'string'
              ? const ['eq', 'ne']
              : const ['eq', 'ne', 'lt', 'le', 'gt', 'ge']);

    // Group signals by extension name.
    final byExt = <String, List<ExtensionSignalCatalogEntry>>{};
    for (final s in signals) {
      (byExt[s.extensionName] ??= []).add(s);
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'SIGNAL',
          style: LockinType.caption(p)
              .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
        ),
        const SizedBox(height: 8),
        if (signals.isEmpty)
          Text(
            'No installed extension signals found in this policy bundle.',
            style: LockinType.small(p),
          )
        else ...[
          for (final entry in byExt.entries) ...[
            Text(
              entry.key,
              style: LockinType.small(p)
                  .copyWith(fontWeight: FontWeight.w700, color: p.text),
            ),
            const SizedBox(height: 6),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final s in entry.value)
                  LockinChip(
                    label: s.displayName,
                    dense: true,
                    selected: s.extensionId == extId && s.signalId == sigId,
                    onTap: () {
                      final defaultVal = switch (s.valueType) {
                        'bool' => true,
                        'int' => 0,
                        'double' => 0.0,
                        _ => '',
                      };
                      final defaultOp = s.operators.isNotEmpty
                          ? s.operators.first
                          : 'eq';
                      _valCtrl.text = '$defaultVal';
                      _emit(
                        extId: s.extensionId,
                        extName: s.extensionName,
                        sigId: s.signalId,
                        sigLabel: s.displayName,
                        valueType: s.valueType,
                        op: defaultOp,
                        value: defaultVal,
                        key: s.keyed ? key : '',
                        failClosed: failClosed,
                      );
                    },
                  ),
              ],
            ),
            const SizedBox(height: 10),
          ],
        ],
        if (selectedSpec != null && selectedSpec.description.isNotEmpty) ...[
          Text(selectedSpec.description, style: LockinType.small(p)),
          const SizedBox(height: 12),
        ],
        if (sigId.isNotEmpty) ...[
          if (selectedSpec?.keyed == true || key.isNotEmpty) ...[
            Text(
              'SIGNAL KEY',
              style: LockinType.caption(p)
                  .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
            ),
            const SizedBox(height: 6),
            TextField(
              controller: _keyCtrl,
              style: LockinType.body(p),
              onChanged: (nextKey) => _emit(
                extId: extId,
                extName: extName,
                sigId: sigId,
                sigLabel: sigLabel,
                valueType: valueType,
                op: op,
                value: rawValue ?? (valueType == 'bool' ? true : 0),
                key: nextKey.trim(),
                failClosed: failClosed,
              ),
              decoration: InputDecoration(
                hintText: 'Key (e.g. place id or network id)',
                filled: true,
                fillColor: p.surfaceHigh.withValues(alpha: 0.45),
                isDense: true,
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(12),
                  borderSide: BorderSide(color: p.line),
                ),
              ),
            ),
            const SizedBox(height: 12),
          ],
          Text(
            'COMPARISON',
            style: LockinType.caption(p)
                .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final o in ops)
                LockinChip(
                  label: _opLabels[o] ?? o,
                  dense: true,
                  selected: op == o,
                  onTap: () => _emit(
                    extId: extId,
                    extName: extName,
                    sigId: sigId,
                    sigLabel: sigLabel,
                    valueType: valueType,
                    op: o,
                    value: rawValue ?? (valueType == 'bool' ? true : 0),
                    key: key,
                    failClosed: failClosed,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 12),
          if (valueType == 'bool')
            Row(
              children: [
                Expanded(
                  child: Text('Expected value', style: LockinType.body(p)),
                ),
                LockinChip(
                  label: 'True',
                  dense: true,
                  selected: rawValue != false,
                  onTap: () => _emit(
                    extId: extId,
                    extName: extName,
                    sigId: sigId,
                    sigLabel: sigLabel,
                    valueType: valueType,
                    op: op,
                    value: true,
                    key: key,
                    failClosed: failClosed,
                  ),
                ),
                const SizedBox(width: 6),
                LockinChip(
                  label: 'False',
                  dense: true,
                  selected: rawValue == false,
                  onTap: () => _emit(
                    extId: extId,
                    extName: extName,
                    sigId: sigId,
                    sigLabel: sigLabel,
                    valueType: valueType,
                    op: op,
                    value: false,
                    key: key,
                    failClosed: failClosed,
                  ),
                ),
              ],
            )
          else
            TextField(
              controller: _valCtrl,
              keyboardType: valueType == 'int' || valueType == 'double'
                  ? const TextInputType.numberWithOptions(
                      signed: true,
                      decimal: true,
                    )
                  : TextInputType.text,
              style: LockinType.body(p),
              onChanged: (txt) {
                final parsed = switch (valueType) {
                  'int' => int.tryParse(txt.trim()) ?? 0,
                  'double' => double.tryParse(txt.trim()) ?? 0.0,
                  _ => txt,
                };
                _emit(
                  extId: extId,
                  extName: extName,
                  sigId: sigId,
                  sigLabel: sigLabel,
                  valueType: valueType,
                  op: op,
                  value: parsed,
                  key: key,
                  failClosed: failClosed,
                );
              },
              decoration: InputDecoration(
                labelText: 'Threshold ($valueType)',
                filled: true,
                fillColor: p.surfaceHigh.withValues(alpha: 0.45),
                isDense: true,
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(12),
                  borderSide: BorderSide(color: p.line),
                ),
              ),
            ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Fail closed when missing', style: LockinType.body(p)),
                    Text(
                      'Match if this signal is unavailable or expired',
                      style: LockinType.small(p),
                    ),
                  ],
                ),
              ),
              LockinSwitch(
                value: failClosed,
                onChanged: (v) => _emit(
                  extId: extId,
                  extName: extName,
                  sigId: sigId,
                  sigLabel: sigLabel,
                  valueType: valueType,
                  op: op,
                  value: rawValue ?? (valueType == 'bool' ? true : 0),
                  key: key,
                  failClosed: v,
                ),
              ),
            ],
          ),
        ],
      ],
    );
  }
}
