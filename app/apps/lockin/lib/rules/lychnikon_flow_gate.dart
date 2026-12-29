import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'flow_gate_ops.dart';

class LychnikonGateMatch {
  const LychnikonGateMatch({
    required this.routines,
    required this.penaltyEnabled,
    required this.penaltyDays,
    required this.failClosed,
    this.incompleteEnabled = true,
  });

  final Set<String> routines;
  final bool incompleteEnabled;
  final bool penaltyEnabled;
  final int penaltyDays;
  final bool failClosed;
}

const _lychnikonRoutineOrder = [
  'morning',
  'evening',
  'readings',
  'weekday_prayers',
  'evening_plains',
];

/// Builds a Lychnikon gate supporting incomplete-only, missed-penalty-only, or both.
Gate? lychnikonGate({
  required Set<String> routines,
  bool incompleteEnabled = true,
  bool penaltyEnabled = false,
  int penaltyDays = 1,
  bool failClosed = false,
}) {
  if (routines.isEmpty || (!incompleteEnabled && !penaltyEnabled)) return null;
  final branches = <Gate>[];
  final days = penaltyDays.clamp(1, 14);
  for (final routine in _lychnikonRoutineOrder) {
    if (!routines.contains(routine)) continue;
    if (incompleteEnabled) {
      branches.add(
        Gate(
          all: GateList(
            gates: [
              _lychnikonBoolGate('${routine}_enabled', true, failClosed),
              _lychnikonBoolGate('${routine}_done', false, failClosed),
            ],
          ),
        ),
      );
    }
    if (penaltyEnabled) {
      branches.add(
        Gate(
          all: GateList(
            gates: [
              _lychnikonIntGate(
                '${routine}_days_since_miss',
                RuleSignalOp.ge,
                0,
                failClosed,
              ),
              _lychnikonIntGate(
                '${routine}_days_since_miss',
                RuleSignalOp.lt,
                days,
                failClosed,
              ),
            ],
          ),
        ),
      );
    }
  }
  if (branches.isEmpty) return null;
  if (branches.length == 1) return branches.single;
  return Gate(any: GateList(gates: branches));
}

Gate? lychnikonGateFromDraft(RuleDraft draft) {
  return lychnikonGate(
    routines: draft.lychnikonRoutines,
    incompleteEnabled: true,
    penaltyEnabled: draft.lychnikonPenaltyEnabled,
    penaltyDays: draft.lychnikonPenaltyDays,
    failClosed: draft.lychnikonFailClosed,
  );
}

Gate _lychnikonBoolGate(String signalId, bool value, bool whenMissing) {
  return Gate(
    signal: SignalGate(
      extensionId: lychnikonExtensionId,
      signalId: signalId,
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_EQ,
        operand: Value(boolValue: value),
      ),
      whenMissing: whenMissing,
    ),
  );
}

Gate _lychnikonIntGate(
  String signalId,
  RuleSignalOp op,
  int value,
  bool whenMissing,
) {
  return Gate(
    signal: SignalGate(
      extensionId: lychnikonExtensionId,
      signalId: signalId,
      comparison: Comparison(
        op: protoOp(op),
        operand: Value(intValue: Int64(value)),
      ),
      whenMissing: whenMissing,
    ),
  );
}

/// Recognizes a Lychnikon routine sub-gate (`ALL(r_enabled, r_done)` or
/// `ANY(...)` of undone / penalty branches) so Basic mode stays editable.
LychnikonGateMatch? extractLychnikonGate(Gate gate) {
  if (gate.whichKind() == Gate_Kind.any) {
    if (gate.any.gates.isEmpty) return null;
    final routines = <String>{};
    var incompleteEnabled = false;
    var penaltyEnabled = false;
    var penaltyDays = 1;
    var failClosed = false;
    for (final child in gate.any.gates) {
      final branch = _matchLychnikonBranch(child);
      if (branch == null) return null;
      routines.add(branch.routine);
      if (branch.penaltyDays != null) {
        penaltyEnabled = true;
        penaltyDays = branch.penaltyDays!;
      } else {
        incompleteEnabled = true;
      }
      failClosed = failClosed || branch.failClosed;
    }
    return LychnikonGateMatch(
      routines: routines,
      incompleteEnabled: incompleteEnabled,
      penaltyEnabled: penaltyEnabled,
      penaltyDays: penaltyDays,
      failClosed: failClosed,
    );
  }
  if (gate.whichKind() == Gate_Kind.all) {
    final branch = _matchLychnikonBranch(gate);
    if (branch == null) return null;
    return LychnikonGateMatch(
      routines: {branch.routine},
      incompleteEnabled: branch.penaltyDays == null,
      penaltyEnabled: branch.penaltyDays != null,
      penaltyDays: branch.penaltyDays ?? 1,
      failClosed: branch.failClosed,
    );
  }
  return null;
}

({String routine, int? penaltyDays, bool failClosed})? _matchLychnikonBranch(
  Gate gate,
) {
  if (gate.whichKind() == Gate_Kind.negate) {
    final inner = gate.negate;
    if (inner.whichKind() != Gate_Kind.signal) return null;
    final s = inner.signal;
    if (s.extensionId != lychnikonExtensionId ||
        !s.signalId.endsWith('_done')) {
      return null;
    }
    if (!s.hasComparison() ||
        s.comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
        !s.comparison.operand.hasBoolValue() ||
        !s.comparison.operand.boolValue) {
      return null;
    }
    final routine = s.signalId.substring(0, s.signalId.length - 5);
    if (!_lychnikonRoutineOrder.contains(routine)) return null;
    return (routine: routine, penaltyDays: null, failClosed: s.whenMissing);
  }
  if (gate.whichKind() == Gate_Kind.signal) {
    final s = gate.signal;
    if (s.extensionId != lychnikonExtensionId ||
        !s.signalId.endsWith('_done')) {
      return null;
    }
    if (!s.hasComparison() ||
        s.comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
        !s.comparison.operand.hasBoolValue() ||
        s.comparison.operand.boolValue) {
      return null;
    }
    final routine = s.signalId.substring(0, s.signalId.length - 5);
    if (!_lychnikonRoutineOrder.contains(routine)) return null;
    return (routine: routine, penaltyDays: null, failClosed: s.whenMissing);
  }
  if (gate.whichKind() != Gate_Kind.all || gate.all.gates.length < 2) {
    return null;
  }
  String? routine;
  var hasEnabled = false;
  var hasDoneFalse = false;
  var hasMissGeZero = false;
  int? missLtDays;
  var failClosed = false;
  for (final child in gate.all.gates) {
    if (child.whichKind() != Gate_Kind.signal) return null;
    final s = child.signal;
    if (s.extensionId != lychnikonExtensionId || !s.hasComparison()) {
      return null;
    }
    failClosed = failClosed || s.whenMissing;
    String? foundRoutine;
    if (s.signalId.endsWith('_enabled') &&
        s.comparison.op == ComparisonOp.COMPARISON_OP_EQ &&
        s.comparison.operand.hasBoolValue() &&
        s.comparison.operand.boolValue) {
      foundRoutine = s.signalId.substring(0, s.signalId.length - 8);
      hasEnabled = true;
    } else if (s.signalId.endsWith('_done') &&
        s.comparison.op == ComparisonOp.COMPARISON_OP_EQ &&
        s.comparison.operand.hasBoolValue() &&
        !s.comparison.operand.boolValue) {
      foundRoutine = s.signalId.substring(0, s.signalId.length - 5);
      hasDoneFalse = true;
    } else if (s.signalId.endsWith('_days_since_miss') &&
        s.comparison.operand.hasIntValue()) {
      foundRoutine = s.signalId.substring(0, s.signalId.length - 16);
      final v = s.comparison.operand.intValue.toInt();
      if (s.comparison.op == ComparisonOp.COMPARISON_OP_GE && v == 0) {
        hasMissGeZero = true;
      } else if (s.comparison.op == ComparisonOp.COMPARISON_OP_LT && v >= 1) {
        missLtDays = v;
      } else {
        return null;
      }
    } else {
      return null;
    }
    if (!_lychnikonRoutineOrder.contains(foundRoutine)) return null;
    if (routine != null && routine != foundRoutine) return null;
    routine = foundRoutine;
  }
  if (routine == null) return null;
  if (hasEnabled && hasDoneFalse && !hasMissGeZero && missLtDays == null) {
    return (routine: routine, penaltyDays: null, failClosed: failClosed);
  }
  if (!hasDoneFalse && hasMissGeZero && missLtDays != null) {
    return (routine: routine, penaltyDays: missLtDays, failClosed: failClosed);
  }
  return null;
}
