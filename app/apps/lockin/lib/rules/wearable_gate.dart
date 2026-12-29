import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

class WearableGateMatch {
  const WearableGateMatch({
    required this.windowMinutes,
    required this.minBpm,
    required this.failClosed,
  });

  final int windowMinutes;
  final int minBpm;
  final bool failClosed;
}

Gate? wearableGateFromDraft(RuleDraft draft) {
  final bpm = draft.wearableMinBpm;
  final window = draft.wearableWindowMinutes;
  if (bpm == null || bpm < 1 || !wearableWindowChoices.contains(window)) {
    return null;
  }
  return Gate(
    signal: SignalGate(
      extensionId: wearableExtensionId,
      signalId: window == 15 ? 'hr_max_15m' : 'hr_max_60m',
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_LT,
        operand: Value(intValue: Int64(bpm)),
      ),
      whenMissing: draft.wearableFailClosed,
    ),
  );
}

bool sameWearable(RuleDraft left, RuleDraft right) {
  return left.wearableWindowMinutes == right.wearableWindowMinutes &&
      left.wearableMinBpm == right.wearableMinBpm &&
      left.wearableFailClosed == right.wearableFailClosed;
}

WearableGateMatch? extractWearableGate(Gate gate) {
  if (gate.whichKind() != Gate_Kind.signal) return null;
  final signal = gate.signal;
  if (signal.extensionId != wearableExtensionId ||
      !signal.hasComparison() ||
      signal.comparison.op != ComparisonOp.COMPARISON_OP_LT ||
      !signal.comparison.operand.hasIntValue()) {
    return null;
  }
  final window = switch (signal.signalId) {
    'hr_max_15m' => 15,
    'hr_max_60m' => 60,
    _ => null,
  };
  if (window == null) return null;
  final bpm = signal.comparison.operand.intValue.toInt();
  if (bpm < 1) return null;
  return WearableGateMatch(
    windowMinutes: window,
    minBpm: bpm,
    failClosed: signal.whenMissing,
  );
}
