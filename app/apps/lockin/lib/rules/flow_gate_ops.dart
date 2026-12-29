import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'days.dart';

/// The child list a gate edit writes into. A missing gate gets a fresh ALL, and
/// a single-leaf gate gets wrapped so the edit has a group to land in.
List<Gate> gateChildren(Flow flow) {
  if (!flow.hasGate()) {
    final all = Gate(all: GateList(gates: []));
    flow.gate = all;
    return all.all.gates;
  }
  switch (flow.gate.whichKind()) {
    case Gate_Kind.all:
      return flow.gate.all.gates;
    case Gate_Kind.any:
      return flow.gate.any.gates;
    case Gate_Kind.negate:
      final all = Gate(all: GateList(gates: [flow.gate.deepCopy()]));
      flow.gate = all;
      return all.all.gates;
    default:
      final all = Gate(all: GateList(gates: [flow.gate.deepCopy()]));
      flow.gate = all;
      return all.all.gates;
  }
}

/// Append draft additions as new children of the stored gate. An addition that
/// restates conditions already stored is a no-op, so a draft rebuilt from the
/// saved gate does not grow the tree on a no-op save.
void appendGateAdditions(Flow flow, List<GateAddition> additions) {
  if (additions.isEmpty) return;
  final children = gateChildren(flow);
  final existing = [for (final child in children) child.writeToBuffer()];
  for (final addition in additions) {
    final built = gateFromAddition(addition);
    if (built == null) continue;
    if (built.whichKind() == Gate_Kind.all ||
        built.whichKind() == Gate_Kind.any) {
      final conditions = _conditionGates(built);
      final restated = conditions.every(
        (condition) => existing.contains(condition.writeToBuffer()),
      );
      if (restated) continue;
      children.add(built);
      existing.add(built.writeToBuffer());
      continue;
    }
    final condition = _conditionGates(built).single;
    if (existing.contains(condition.writeToBuffer())) continue;
    children.add(condition.deepCopy());
    existing.add(condition.writeToBuffer());
  }
}

void appendQuotaSibling(Flow flow) {
  final children = gateChildren(flow);
  for (var index = 0; index < children.length; index++) {
    if (children[index].whichKind() != Gate_Kind.quota) continue;
    children.insert(index + 1, children[index].deepCopy());
    return;
  }
}

void removeGateChild(Flow flow, int index) {
  final children = gateChildren(flow);
  if (children.length < 2) return;
  if (index < 0 || index >= children.length) return;
  children.removeAt(index);
}

void reorderGateChildren(Flow flow, List<int> order) {
  final children = gateChildren(flow);
  if (order.length != children.length) return;
  final seen = <int>{};
  for (final index in order) {
    if (index < 0 || index >= children.length || !seen.add(index)) return;
  }
  final next = [for (final index in order) children[index]];
  children
    ..clear()
    ..addAll(next);
}

void wrapGateNot(Flow flow, int index) {
  final children = gateChildren(flow);
  if (index < 0 || index >= children.length) return;
  final inner = children[index].deepCopy();
  children[index] = Gate(negate: inner);
}

/// One condition inside a composite gate, as a gate.
List<Gate> _conditionGates(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.all:
      return [for (final child in gate.all.gates) ..._conditionGates(child)];
    case Gate_Kind.any:
      return [for (final child in gate.any.gates) ..._conditionGates(child)];
    case Gate_Kind.negate:
      return [
        for (final inner in _conditionGates(gate.negate))
          Gate(negate: inner.deepCopy()),
      ];
    default:
      return [gate.deepCopy()];
  }
}

/// Build the gate an addition spells, or null when an unfinished addition has
/// nothing to build.
Gate? gateFromAddition(GateAddition addition) {
  final gate = switch (addition.kind) {
    GateAddKind.schedule => Gate(
      nodeId: addition.nodeId,
      schedule: ScheduleGate(
        windows: [
          WeeklyWindow(
            days: dayValues(addition.days),
            startMinute: addition.startMinute,
            endMinute: addition.endMinute,
          ),
        ],
      ),
    ),
    GateAddKind.quota => Gate(
      nodeId: addition.nodeId,
      quota: QuotaGate(
        metric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
        window: QuotaWindow.QUOTA_WINDOW_DAY,
        limit: Int64(addition.limitMinutes),
        direction: QuotaDirection.QUOTA_DIRECTION_REACHED,
      ),
    ),
    GateAddKind.cooldown => Gate(
      nodeId: addition.nodeId,
      cooldown: CooldownGate(
        useMinutes: addition.useMinutes,
        waitMinutes: addition.restMinutes,
      ),
    ),
    GateAddKind.always => Gate(nodeId: addition.nodeId),
    GateAddKind.signal =>
      addition.clause == null ? null : _clauseGate(addition.clause!),
    GateAddKind.all => Gate(
      nodeId: addition.nodeId,
      all: GateList(
        gates: [
          for (final child in addition.children) ?gateFromAddition(child),
        ],
      ),
    ),
    GateAddKind.any => Gate(
      nodeId: addition.nodeId,
      any: GateList(
        gates: [
          for (final child in addition.children) ?gateFromAddition(child),
        ],
      ),
    ),
  };
  if (gate == null || !addition.negated) return gate;
  return Gate(nodeId: '${addition.nodeId}-not', negate: gate);
}

List<RuleSignalChoice> ruleSignalChoices(PolicyBundle bundle) {
  final choices = <RuleSignalChoice>[];
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    for (final spec in installed.manifest.signals) {
      if (spec.id.isEmpty) continue;
      choices.add(
        RuleSignalChoice(
          extensionId: installed.manifest.id,
          id: spec.id,
          label: spec.displayName.isEmpty ? spec.id : spec.displayName,
          number:
              spec.type == ValueType.VALUE_TYPE_INT ||
              spec.type == ValueType.VALUE_TYPE_DOUBLE,
          valueType: _choiceValueType(spec.type),
          keyed: spec.keyed,
          unit: spec.unit,
          minValue: spec.minValue,
          maxValue: spec.maxValue,
          maxAgeMs: spec.maxAgeMs.toInt(),
          operators: _choiceOperators(spec.operators),
        ),
      );
    }
  }
  return choices;
}

RuleSignalValueType _choiceValueType(ValueType? type) => switch (type) {
  ValueType.VALUE_TYPE_BOOL => RuleSignalValueType.boolValue,
  ValueType.VALUE_TYPE_INT => RuleSignalValueType.intValue,
  ValueType.VALUE_TYPE_DOUBLE => RuleSignalValueType.doubleValue,
  ValueType.VALUE_TYPE_STRING => RuleSignalValueType.stringValue,
  _ => RuleSignalValueType.boolValue,
};

List<RuleSignalOp> _choiceOperators(List<ComparisonOp>? operators) {
  if (operators == null || operators.isEmpty) return const [RuleSignalOp.eq];
  return [for (final op in operators) _draftOp(op)];
}

Gate signalGate(RuleSignalClause clause) {
  return Gate(
    signal: SignalGate(
      extensionId: clause.extensionId,
      signalId: clause.signalId,
      key: clause.key,
      comparison: _comparison(clause),
      whenMissing: clause.whenMissing,
    ),
  );
}

Gate _clauseGate(RuleSignalClause clause) => signalGate(clause);

Comparison _comparison(RuleSignalClause clause) {
  return Comparison(op: protoOp(clause.op), operand: _valueOf(clause));
}

RuleSignalClause? clauseFrom(SignalGate gate) {
  if (!gate.hasComparison()) return null;
  final comparison = gate.comparison;
  if (!comparison.hasOperand()) return null;
  final operand = comparison.operand;
  final kind = operand.whichKind();
  final type = switch (kind) {
    Value_Kind.boolValue => RuleSignalValueType.boolValue,
    Value_Kind.intValue => RuleSignalValueType.intValue,
    Value_Kind.doubleValue => RuleSignalValueType.doubleValue,
    Value_Kind.stringValue => RuleSignalValueType.stringValue,
    _ => null,
  };
  if (type == null) return null;
  return RuleSignalClause(
    extensionId: gate.extensionId,
    signalId: gate.signalId,
    label: gate.signalId,
    number: type != RuleSignalValueType.boolValue,
    valueType: type,
    op: _draftOp(comparison.op),
    boolValue: kind == Value_Kind.boolValue ? operand.boolValue : true,
    intValue: kind == Value_Kind.intValue ? operand.intValue.toInt() : 0,
    stringValue: kind == Value_Kind.stringValue ? operand.stringValue : '',
    doubleValue: kind == Value_Kind.doubleValue ? operand.doubleValue : 0,
    key: gate.key,
    whenMissing: gate.whenMissing,
  );
}

ComparisonOp protoOp(RuleSignalOp op) {
  return switch (op) {
    RuleSignalOp.eq => ComparisonOp.COMPARISON_OP_EQ,
    RuleSignalOp.ne => ComparisonOp.COMPARISON_OP_NE,
    RuleSignalOp.lt => ComparisonOp.COMPARISON_OP_LT,
    RuleSignalOp.le => ComparisonOp.COMPARISON_OP_LE,
    RuleSignalOp.gt => ComparisonOp.COMPARISON_OP_GT,
    RuleSignalOp.ge => ComparisonOp.COMPARISON_OP_GE,
    RuleSignalOp.contains => ComparisonOp.COMPARISON_OP_CONTAINS,
  };
}

RuleSignalOp _draftOp(ComparisonOp op) {
  return switch (op) {
    ComparisonOp.COMPARISON_OP_NE => RuleSignalOp.ne,
    ComparisonOp.COMPARISON_OP_LT => RuleSignalOp.lt,
    ComparisonOp.COMPARISON_OP_LE => RuleSignalOp.le,
    ComparisonOp.COMPARISON_OP_GT => RuleSignalOp.gt,
    ComparisonOp.COMPARISON_OP_GE => RuleSignalOp.ge,
    ComparisonOp.COMPARISON_OP_CONTAINS => RuleSignalOp.contains,
    _ => RuleSignalOp.eq,
  };
}

Value _valueOf(RuleSignalClause clause) {
  final type = clause.valueType;
  if (type == RuleSignalValueType.stringValue) {
    return Value(stringValue: clause.stringValue);
  }
  if (type == RuleSignalValueType.doubleValue) {
    return Value(doubleValue: clause.doubleValue);
  }
  if (type == RuleSignalValueType.intValue) {
    return Value(intValue: Int64(clause.intValue));
  }
  if (type == RuleSignalValueType.boolValue) {
    return Value(boolValue: clause.boolValue);
  }
  if (clause.number) {
    return Value(intValue: Int64(clause.intValue));
  }
  return Value(boolValue: clause.boolValue);
}
