import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

class HealthConnectGateMatch {
  const HealthConnectGateMatch({
    required this.checks,
    required this.maxDaysSinceWorkout,
    required this.failClosed,
  });

  final List<CalorieRangeCheck> checks;
  final int? maxDaysSinceWorkout;
  final bool failClosed;
}

const _metrics = {'nutrition', 'active', 'total'};

Gate? healthConnectGateFromDraft(RuleDraft draft) {
  final failClosed = draft.healthFailClosed;
  final branches = <Gate>[];
  for (final check in draft.healthCalorieChecks) {
    if (!_metrics.contains(check.metric) ||
        !healthWindowDays.contains(check.windowDays)) {
      continue;
    }
    final parts = <Gate>[
      if (check.minKcal != null)
        _healthInt(
          check.signalId,
          ComparisonOp.COMPARISON_OP_LT,
          check.minKcal!,
          failClosed,
        ),
      if (check.maxKcal != null)
        _healthInt(
          check.signalId,
          ComparisonOp.COMPARISON_OP_GT,
          check.maxKcal!,
          failClosed,
        ),
    ];
    if (parts.isEmpty) continue;
    branches.add(
      parts.length == 1 ? parts.single : Gate(any: GateList(gates: parts)),
    );
  }
  final days = draft.healthMaxDaysSinceWorkout;
  if (days != null && days >= 1) {
    branches.add(
      Gate(
        any: GateList(
          gates: [
            _healthInt(
              'days_since_workout',
              ComparisonOp.COMPARISON_OP_GE,
              days,
              failClosed,
            ),
            _healthInt(
              'days_since_workout',
              ComparisonOp.COMPARISON_OP_EQ,
              -1,
              failClosed,
            ),
          ],
        ),
      ),
    );
  }
  if (branches.isEmpty) return null;
  if (branches.length == 1) return branches.single;
  return Gate(any: GateList(gates: branches));
}

bool sameHealthConnect(RuleDraft left, RuleDraft right) {
  if (left.healthFailClosed != right.healthFailClosed ||
      left.healthMaxDaysSinceWorkout != right.healthMaxDaysSinceWorkout ||
      left.healthCalorieChecks.length != right.healthCalorieChecks.length) {
    return false;
  }
  for (var i = 0; i < left.healthCalorieChecks.length; i++) {
    final a = left.healthCalorieChecks[i];
    final b = right.healthCalorieChecks[i];
    if (a.metric != b.metric ||
        a.windowDays != b.windowDays ||
        a.minKcal != b.minKcal ||
        a.maxKcal != b.maxKcal) {
      return false;
    }
  }
  return true;
}

HealthConnectGateMatch? extractHealthConnectGate(Gate gate) {
  final pieces = _pieces(gate);
  if (pieces == null || pieces.isEmpty) return null;
  final checks = <CalorieRangeCheck>[];
  int? days;
  var none = false;
  var failClosed = false;
  for (final piece in pieces) {
    failClosed = failClosed || piece.failClosed;
    final check = piece.check;
    if (check != null) checks.add(check);
    if (piece.days != null) {
      if (days != null) return null;
      days = piece.days;
    }
    none = none || piece.none;
  }
  if (days != null && !none) return null;
  if (checks.isEmpty && days == null) return null;
  return HealthConnectGateMatch(
    checks: checks,
    maxDaysSinceWorkout: days,
    failClosed: failClosed,
  );
}

List<_Piece>? _pieces(Gate gate) {
  final one = _branch(gate);
  if (one != null) return [one];
  if (gate.whichKind() != Gate_Kind.any) return null;
  final pieces = <_Piece>[];
  for (final child in gate.any.gates) {
    final piece = _branch(child);
    if (piece == null) return null;
    pieces.add(piece);
  }
  return pieces;
}

_Piece? _branch(Gate gate) {
  if (gate.whichKind() == Gate_Kind.signal) return _signal(gate.signal);
  if (gate.whichKind() != Gate_Kind.any && gate.whichKind() != Gate_Kind.all) {
    return null;
  }
  final children = gate.whichKind() == Gate_Kind.any
      ? gate.any.gates
      : gate.all.gates;
  if (children.isEmpty) return null;
  CalorieRangeCheck? check;
  int? days;
  var none = false;
  var failClosed = false;
  for (final child in children) {
    if (child.whichKind() != Gate_Kind.signal) return null;
    final piece = _signal(child.signal);
    if (piece == null) return null;
    failClosed = failClosed || piece.failClosed;
    final found = piece.check;
    if (found != null) {
      if (days != null || none) return null;
      if (check != null &&
          (check.metric != found.metric ||
              check.windowDays != found.windowDays)) {
        return null;
      }
      check = CalorieRangeCheck(
        metric: found.metric,
        windowDays: found.windowDays,
        minKcal: found.minKcal ?? check?.minKcal,
        maxKcal: found.maxKcal ?? check?.maxKcal,
      );
    } else {
      if (check != null) return null;
      if (piece.days != null) {
        if (days != null && days != piece.days) return null;
        days = piece.days;
      }
      none = none || piece.none;
    }
  }
  if (check == null && days == null) return null;
  return _Piece(check: check, days: days, none: none, failClosed: failClosed);
}

_Piece? _signal(SignalGate signal) {
  if (signal.extensionId != healthConnectExtensionId ||
      !signal.hasComparison() ||
      !signal.comparison.operand.hasIntValue()) {
    return null;
  }
  final value = signal.comparison.operand.intValue.toInt();
  final op = signal.comparison.op;
  final calorie = RegExp(r'^(nutrition|active|total)_kcal_(1|3|7|14|30)d$')
      .firstMatch(signal.signalId);
  if (calorie != null) {
    if (op == ComparisonOp.COMPARISON_OP_LT) {
      return _Piece(
        check: CalorieRangeCheck(
          metric: calorie.group(1)!,
          windowDays: int.parse(calorie.group(2)!),
          minKcal: value,
        ),
        failClosed: signal.whenMissing,
      );
    }
    if (op == ComparisonOp.COMPARISON_OP_GT) {
      return _Piece(
        check: CalorieRangeCheck(
          metric: calorie.group(1)!,
          windowDays: int.parse(calorie.group(2)!),
          maxKcal: value,
        ),
        failClosed: signal.whenMissing,
      );
    }
    return null;
  }
  if (signal.signalId != 'days_since_workout') return null;
  if (op == ComparisonOp.COMPARISON_OP_GE && value >= 1) {
    return _Piece(days: value, failClosed: signal.whenMissing);
  }
  if (op == ComparisonOp.COMPARISON_OP_EQ && value == -1) {
    return _Piece(none: true, failClosed: signal.whenMissing);
  }
  return null;
}

Gate _healthInt(String signalId, ComparisonOp op, int value, bool whenMissing) {
  return Gate(
    signal: SignalGate(
      extensionId: healthConnectExtensionId,
      signalId: signalId,
      comparison: Comparison(
        op: op,
        operand: Value(intValue: Int64(value)),
      ),
      whenMissing: whenMissing,
    ),
  );
}

class _Piece {
  const _Piece({
    this.check,
    this.days,
    this.none = false,
    this.failClosed = false,
  });

  final CalorieRangeCheck? check;
  final int? days;
  final bool none;
  final bool failClosed;
}
