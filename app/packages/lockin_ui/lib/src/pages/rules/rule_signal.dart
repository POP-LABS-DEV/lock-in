import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_chip.dart';
import '../../lockin_text_field.dart';
import '../../section_label.dart';
import '../../type.dart';

/// How a rule compares one extension fact.
enum RuleSignalOp { eq, ne, lt, le, gt, ge, contains }

/// The kind of value a typed fact row edits. Mirrors the manifest's ValueType.
enum RuleSignalValueType { boolValue, intValue, doubleValue, stringValue }

bool _isBoolType(RuleSignalValueType? t, bool n) =>
    t == RuleSignalValueType.boolValue || (t == null && !n);

bool _isNumberType(RuleSignalValueType? t, bool n) =>
    t == RuleSignalValueType.intValue ||
    t == RuleSignalValueType.doubleValue ||
    (t == null && n);

/// A fact an installed extension publishes. [number] is an int. Otherwise bool.
class RuleSignalChoice {
  const RuleSignalChoice({
    required this.extensionId,
    required this.id,
    required this.label,
    required this.number,
    this.valueType,
    this.keyed = false,
    this.unit = '',
    this.minValue,
    this.maxValue,
    this.maxAgeMs,
    this.operators = const [RuleSignalOp.eq],
  });

  final String extensionId, id, label, unit;
  final bool number, keyed;
  final RuleSignalValueType? valueType;
  final double? minValue, maxValue;
  final int? maxAgeMs;
  final List<RuleSignalOp> operators;

  bool get isBool => _isBoolType(valueType, number);
  bool get isString => valueType == RuleSignalValueType.stringValue;
  bool get isNumber => _isNumberType(valueType, number);
}

/// One fact the rule requires, on top of its schedule, limit, or cooldown.
class RuleSignalClause {
  const RuleSignalClause({
    required this.extensionId,
    required this.signalId,
    required this.label,
    this.number = false,
    this.op = RuleSignalOp.eq,
    this.boolValue = true,
    this.intValue = 0,
    this.valueType,
    this.stringValue = '',
    this.doubleValue = 0,
    this.key = '',
    this.unit = '',
    this.minValue,
    this.maxValue,
    this.maxAgeMs,
    this.operators = const [RuleSignalOp.eq],
    this.whenMissing = false,
  });

  final String extensionId, signalId, label, stringValue, key, unit;
  final bool number, boolValue, whenMissing;
  final RuleSignalOp op;
  final int intValue;
  final RuleSignalValueType? valueType;
  final double doubleValue;
  final double? minValue, maxValue;
  final int? maxAgeMs;
  final List<RuleSignalOp> operators;

  bool get isBool => _isBoolType(valueType, number);
  bool get isString => valueType == RuleSignalValueType.stringValue;
  bool get isNumber => _isNumberType(valueType, number);
  bool get isKeyed => key.isNotEmpty;

  String get line {
    if (isKeyed) return '$label key: $key';
    if (isBool) return '$label is ${boolValue ? 'true' : 'false'}';
    if (isString) return '$label ${ruleSignalOpLabel(op)} $stringValue';
    final amt = valueType == RuleSignalValueType.doubleValue
        ? doubleValue
        : intValue;
    return '$label ${ruleSignalOpLabel(op)} $amt';
  }

  RuleSignalClause copyWith({
    RuleSignalChoice? meta,
    RuleSignalOp? op,
    bool? boolValue,
    int? intValue,
    double? doubleValue,
    String? stringValue,
  }) => RuleSignalClause(
    extensionId: extensionId,
    signalId: signalId,
    label: meta?.label ?? label,
    number: meta?.number ?? number,
    valueType: meta?.valueType ?? valueType,
    op: op ?? this.op,
    boolValue: boolValue ?? this.boolValue,
    intValue: intValue ?? this.intValue,
    stringValue: stringValue ?? this.stringValue,
    doubleValue: doubleValue ?? this.doubleValue,
    key: key,
    unit: meta?.unit ?? unit,
    minValue: meta?.minValue ?? minValue,
    maxValue: meta?.maxValue ?? maxValue,
    maxAgeMs: meta?.maxAgeMs ?? maxAgeMs,
    operators: meta?.operators ?? operators,
    whenMissing: whenMissing,
  );

  RuleSignalClause labeled(List<RuleSignalChoice> choices) {
    for (final c in choices) {
      if (c.extensionId == extensionId && c.id == signalId) {
        return copyWith(meta: c);
      }
    }
    return this;
  }
}

String _fmtNum(double v) =>
    v == v.roundToDouble() ? v.round().toString() : v.toString();

String ruleSignalOpLabel(RuleSignalOp op) => switch (op) {
  RuleSignalOp.eq => '=',
  RuleSignalOp.ne => '≠',
  RuleSignalOp.lt => '<',
  RuleSignalOp.le => '≤',
  RuleSignalOp.gt => '>',
  RuleSignalOp.ge => '≥',
  RuleSignalOp.contains => 'contains',
};

RuleSignalClause clauseFor(RuleSignalChoice c) => RuleSignalClause(
  extensionId: c.extensionId,
  signalId: c.id,
  label: c.label,
  op: c.operators.contains(RuleSignalOp.eq)
      ? RuleSignalOp.eq
      : c.operators.first,
  boolValue: false,
  intValue: 1,
).copyWith(meta: c);

/// Extension facts the rule requires on top of its primary condition.
class RuleSignalSection extends StatelessWidget {
  const RuleSignalSection({
    super.key,
    required this.choices,
    required this.clauses,
    required this.onChanged,
    this.structural = true,
    this.locked = const {},
  });

  final List<RuleSignalChoice> choices;
  final List<RuleSignalClause> clauses;
  final ValueChanged<List<RuleSignalClause>> onChanged;
  final bool structural;
  final Set<String> locked;

  @override
  Widget build(BuildContext context) {
    if (choices.isEmpty && clauses.isEmpty) return const SizedBox.shrink();
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        const SectionLabel(text: 'Custom signals'),
        const SizedBox(height: 2),
        Text(
          'Require extension facts to match alongside this rule.',
          style: LockinType.small(palette),
        ),
        if (clauses.isNotEmpty) const SizedBox(height: 8),
        for (var i = 0; i < clauses.length; i++)
          _FactRow(
            clause: clauses[i],
            enabled: !locked.contains(
              '${clauses[i].extensionId}\n${clauses[i].signalId}',
            ),
            structural: structural,
            onChanged: (next) => onChanged([...clauses]..[i] = next),
            onRemove: () => onChanged([...clauses]..removeAt(i)),
          ),
        if (choices.isNotEmpty) ...[
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final choice in choices)
                LockinChip(
                  label: choice.label,
                  icon: Icons.sensors_outlined,
                  dense: true,
                  onTap: !choice.keyed && structural
                      ? () => onChanged([...clauses, clauseFor(choice)])
                      : null,
                ),
            ],
          ),
        ],
      ],
    );
  }
}

class _FactRow extends StatefulWidget {
  const _FactRow({
    required this.clause,
    required this.enabled,
    required this.structural,
    required this.onChanged,
    required this.onRemove,
  });

  final RuleSignalClause clause;
  final bool enabled, structural;
  final ValueChanged<RuleSignalClause> onChanged;
  final VoidCallback onRemove;

  @override
  State<_FactRow> createState() => _FactRowState();
}

class _FactRowState extends State<_FactRow> {
  final _text = TextEditingController();
  String? _error;

  @override
  void initState() {
    super.initState();
    final c = widget.clause;
    if (c.isString && !c.isKeyed) {
      _text.text = c.stringValue;
    } else if (c.isNumber && !c.isKeyed) {
      _text.text = c.valueType == RuleSignalValueType.doubleValue
          ? '${c.doubleValue}'
          : '${c.intValue}';
    }
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final c = widget.clause;
    final ops = {c.op, ...c.operators}.toList();
    return Container(
      margin: const EdgeInsets.only(bottom: 8),
      padding: const EdgeInsets.fromLTRB(10, 8, 6, 10),
      decoration: BoxDecoration(
        color: palette.surfaceHigh.withValues(alpha: 0.48),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: palette.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              Icon(Icons.sensors_outlined, size: 15, color: palette.ok),
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  c.label,
                  style: LockinType.title(palette).copyWith(fontSize: 14.5),
                ),
              ),
              LockinButton(
                label: 'Remove',
                kind: LockinButtonKind.quiet,
                onPressed: widget.enabled && widget.structural
                    ? widget.onRemove
                    : null,
              ),
            ],
          ),
          const SizedBox(height: 6),
          if (c.isBool)
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final (lbl, v) in const [
                  ('Is true', true),
                  ('Is false', false),
                ])
                  LockinChip(
                    label: lbl,
                    dense: true,
                    selected: widget.enabled && c.boolValue == v,
                    onTap: widget.enabled
                        ? () => widget.onChanged(
                            c.copyWith(boolValue: v, op: RuleSignalOp.eq),
                          )
                        : null,
                  ),
              ],
            ),
          if (!c.isKeyed && (c.isString || c.isNumber)) ...[
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final op in ops)
                  if (c.isString
                      ? op == RuleSignalOp.contains
                      : op != RuleSignalOp.ne)
                    LockinChip(
                      label: ruleSignalOpLabel(op),
                      dense: true,
                      selected: widget.enabled && c.op == op,
                      onTap: widget.enabled
                          ? () => widget.onChanged(c.copyWith(op: op))
                          : null,
                    ),
              ],
            ),
            const SizedBox(height: 6),
            LockinTextField(
              hint: c.isString
                  ? 'Contains'
                  : (c.unit.isEmpty ? 'Number' : 'Number (${c.unit})'),
              controller: _text,
              minLines: 1,
              error: _error,
              onChanged: (_) => c.isString
                  ? widget.onChanged(c.copyWith(stringValue: _text.text))
                  : _applyNumber(),
            ),
          ],
          if (c.isKeyed)
            Row(
              children: [
                LockinChip(label: 'Key: ${c.key}', dense: true),
                const SizedBox(width: 8),
                Text('Key picker coming', style: LockinType.small(palette)),
              ],
            ),
        ],
      ),
    );
  }

  void _applyNumber() {
    final parsed = double.tryParse(_text.text.trim());
    final c = widget.clause;
    final err = parsed == null
        ? 'A number is needed.'
        : (c.minValue != null && parsed < c.minValue!)
        ? 'At least ${_fmtNum(c.minValue!)}.'
        : (c.maxValue != null && parsed > c.maxValue!)
        ? 'At most ${_fmtNum(c.maxValue!)}.'
        : null;
    setState(() {
      _error = err;
      if (err == null && parsed != null) {
        final isDouble = c.valueType == RuleSignalValueType.doubleValue;
        widget.onChanged(
          c.copyWith(
            intValue: isDouble ? c.intValue : parsed.round(),
            doubleValue: isDouble ? parsed : c.doubleValue,
          ),
        );
      }
    });
  }
}
