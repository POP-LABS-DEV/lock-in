import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

class CalendarGateMatch {
  const CalendarGateMatch({
    required this.gapMinutes,
    required this.unloggedMinutes,
    required this.failClosed,
  });

  final int? gapMinutes;
  final int? unloggedMinutes;
  final bool failClosed;
}

Gate? calendarGateFromDraft(RuleDraft draft) {
  final failClosed = draft.calendarFailClosed;
  final parts = <Gate>[
    if (draft.calendarGapMinutes != null && draft.calendarGapMinutes! >= 1)
      _calendarInt(calendarGapSignalId, draft.calendarGapMinutes!, failClosed),
    if (draft.calendarUnloggedMinutes != null &&
        draft.calendarUnloggedMinutes! >= 1)
      _calendarInt(
        calendarUnloggedSignalId,
        draft.calendarUnloggedMinutes!,
        failClosed,
      ),
  ];
  if (parts.isEmpty) return null;
  if (parts.length == 1) return parts.single;
  return Gate(any: GateList(gates: parts));
}

bool sameCalendar(RuleDraft left, RuleDraft right) {
  return left.calendarGapMinutes == right.calendarGapMinutes &&
      left.calendarUnloggedMinutes == right.calendarUnloggedMinutes &&
      left.calendarFailClosed == right.calendarFailClosed;
}

CalendarGateMatch? extractCalendarGate(Gate gate) {
  final pieces = _pieces(gate);
  if (pieces == null || pieces.isEmpty) return null;
  int? gap;
  int? unlogged;
  var failClosed = false;
  for (final piece in pieces) {
    failClosed = failClosed || piece.failClosed;
    if (piece.gap != null) {
      if (gap != null) return null;
      gap = piece.gap;
    }
    if (piece.unlogged != null) {
      if (unlogged != null) return null;
      unlogged = piece.unlogged;
    }
  }
  if (gap == null && unlogged == null) return null;
  return CalendarGateMatch(
    gapMinutes: gap,
    unloggedMinutes: unlogged,
    failClosed: failClosed,
  );
}

List<_Piece>? _pieces(Gate gate) {
  final one = _signal(gate);
  if (one != null) return [one];
  if (gate.whichKind() != Gate_Kind.any) return null;
  final pieces = <_Piece>[];
  for (final child in gate.any.gates) {
    final piece = _signal(child);
    if (piece == null) return null;
    pieces.add(piece);
  }
  return pieces;
}

_Piece? _signal(Gate gate) {
  if (gate.whichKind() != Gate_Kind.signal) return null;
  final signal = gate.signal;
  if (signal.extensionId != calendarExtensionId ||
      !signal.hasComparison() ||
      signal.comparison.op != ComparisonOp.COMPARISON_OP_GE ||
      !signal.comparison.operand.hasIntValue()) {
    return null;
  }
  final value = signal.comparison.operand.intValue.toInt();
  if (value < 1) return null;
  if (signal.signalId == calendarGapSignalId) {
    return _Piece(gap: value, failClosed: signal.whenMissing);
  }
  if (signal.signalId == calendarUnloggedSignalId) {
    return _Piece(unlogged: value, failClosed: signal.whenMissing);
  }
  return null;
}

Gate _calendarInt(String signalId, int value, bool whenMissing) {
  return Gate(
    signal: SignalGate(
      extensionId: calendarExtensionId,
      signalId: signalId,
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_GE,
        operand: Value(intValue: Int64(value)),
      ),
      whenMissing: whenMissing,
    ),
  );
}

class _Piece {
  const _Piece({this.gap, this.unlogged, this.failClosed = false});

  final int? gap;
  final int? unlogged;
  final bool failClosed;
}
