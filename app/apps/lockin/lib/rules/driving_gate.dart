import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const drivingExtensionId = 'lock-in.extension.driving';

Gate? drivingGateFromDraft(RuleDraft draft) {
  final warn = draft.drivingWarnHoldS;
  final punish = draft.drivingPunishHoldS;
  if ((warn == null || warn < 1) && (punish == null || punish < 1)) {
    return null;
  }
  if (!draft.drivingUseCap && !draft.drivingUseLimit) return null;
  final failClosed = draft.drivingFailClosed;
  final branches = <Gate>[];
  final threshold = punish ?? warn!;
  if (draft.drivingUseCap) {
    branches.add(
      _drivingInt(
        'over_cap_for_s',
        ComparisonOp.COMPARISON_OP_GE,
        threshold,
        failClosed,
      ),
    );
  }
  if (draft.drivingUseLimit) {
    branches.add(
      _drivingInt(
        'over_limit_for_s',
        ComparisonOp.COMPARISON_OP_GE,
        threshold,
        failClosed,
      ),
    );
  }
  if (branches.isEmpty) return null;
  if (branches.length == 1) return branches.single;
  return Gate(any: GateList(gates: branches));
}

bool sameDriving(RuleDraft left, RuleDraft right) {
  return left.drivingWarnHoldS == right.drivingWarnHoldS &&
      left.drivingPunishHoldS == right.drivingPunishHoldS &&
      left.drivingUseCap == right.drivingUseCap &&
      left.drivingUseLimit == right.drivingUseLimit &&
      left.drivingFailClosed == right.drivingFailClosed;
}

({
  int? warnHoldS,
  int? punishHoldS,
  bool useCap,
  bool useLimit,
  bool failClosed,
})?
extractDrivingGate(Gate? gate) {
  if (gate == null) return null;
  final hits = <_Hit>[];
  _collect(gate, hits);
  if (hits.isEmpty) return null;
  var useCap = false;
  var useLimit = false;
  var failClosed = false;
  int? minHold;
  for (final hit in hits) {
    if (hit.signalId == 'over_cap_for_s') useCap = true;
    if (hit.signalId == 'over_limit_for_s') useLimit = true;
    failClosed = failClosed || hit.failClosed;
    minHold = minHold == null
        ? hit.threshold
        : (hit.threshold < minHold ? hit.threshold : minHold);
  }
  return (
    warnHoldS: minHold,
    punishHoldS: minHold,
    useCap: useCap,
    useLimit: useLimit,
    failClosed: failClosed,
  );
}

Gate _drivingInt(String signalId, ComparisonOp op, int value, bool failClosed) {
  return Gate(
    signal: SignalGate(
      extensionId: drivingExtensionId,
      signalId: signalId,
      comparison: Comparison(
        op: op,
        operand: Value(intValue: Int64(value)),
      ),
      whenMissing: failClosed,
    ),
  );
}

class _Hit {
  const _Hit(this.signalId, this.threshold, this.failClosed);
  final String signalId;
  final int threshold;
  final bool failClosed;
}

void _collect(Gate gate, List<_Hit> out) {
  switch (gate.whichKind()) {
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        _collect(child, out);
      }
    case Gate_Kind.any:
      for (final child in gate.any.gates) {
        _collect(child, out);
      }
    case Gate_Kind.negate:
      _collect(gate.negate, out);
    case Gate_Kind.signal:
      final signal = gate.signal;
      if (signal.extensionId != drivingExtensionId) return;
      if (signal.signalId != 'over_cap_for_s' &&
          signal.signalId != 'over_limit_for_s') {
        return;
      }
      if (!signal.hasComparison() || !signal.comparison.operand.hasIntValue()) {
        return;
      }
      out.add(
        _Hit(
          signal.signalId,
          signal.comparison.operand.intValue.toInt(),
          signal.whenMissing,
        ),
      );
    default:
      break;
  }
}
