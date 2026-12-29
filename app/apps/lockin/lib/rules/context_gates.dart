import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

class LocationGateMatch {
  const LocationGateMatch({
    required this.placeIds,
    required this.mode,
    required this.dwellMinutes,
    required this.failClosed,
  });

  final Set<String> placeIds;
  final LocationRuleMode mode;
  final int dwellMinutes;
  final bool failClosed;
}

class NetworkGateMatch {
  const NetworkGateMatch({
    required this.networkIds,
    required this.includeUnknownWifi,
    required this.includeOffline,
    required this.mode,
    required this.failClosed,
  });

  final Set<String> networkIds;
  final bool includeUnknownWifi;
  final bool includeOffline;
  final NetworkRuleMode mode;
  final bool failClosed;
}

class BluetoothGateMatch {
  const BluetoothGateMatch({
    required this.deviceIds,
    required this.mode,
    required this.failClosed,
  });

  final Set<String> deviceIds;
  final BluetoothRuleMode mode;
  final bool failClosed;
}

Gate? locationGateFromDraft(RuleDraft draft) {
  if (draft.locationPlaceIds.isEmpty) return null;
  final sorted = draft.locationPlaceIds.toList()..sort();
  final failClosed = draft.locationFailClosed;
  final dwell = draft.locationDwellMinutes.clamp(5, 180);
  final leaves = <Gate>[
    for (final id in sorted)
      switch (draft.locationMode) {
        LocationRuleMode.insideAny => _ctxBoolGate(
          signalInsidePlace,
          id,
          true,
          failClosed,
        ),
        LocationRuleMode.outsideAll => _ctxBoolGate(
          signalInsidePlace,
          id,
          false,
          failClosed,
        ),
        LocationRuleMode.dwellGoal => _ctxIntLtGate(
          signalPlaceDwellMinutesToday,
          id,
          dwell,
          failClosed,
        ),
      },
  ];
  if (leaves.length == 1) return leaves.single;
  return draft.locationMode == LocationRuleMode.insideAny
      ? Gate(any: GateList(gates: leaves))
      : Gate(all: GateList(gates: leaves));
}

Gate? networkGateFromDraft(RuleDraft draft) {
  if (draft.networkIds.isEmpty &&
      !draft.networkIncludeUnknownWifi &&
      !draft.networkIncludeOffline) {
    return null;
  }
  final want = draft.networkMode == NetworkRuleMode.onAny;
  final failClosed = draft.networkFailClosed;
  final sorted = draft.networkIds.toList()..sort();
  final leaves = <Gate>[
    for (final id in sorted)
      _ctxBoolGate(signalNetworkConnected, id, want, failClosed),
    if (draft.networkIncludeUnknownWifi)
      _ctxBoolGate(signalUnknownWifi, '', want, failClosed),
    if (draft.networkIncludeOffline)
      _ctxBoolGate(signalNetworkOffline, '', want, failClosed),
  ];
  if (leaves.length == 1) return leaves.single;
  return want
      ? Gate(any: GateList(gates: leaves))
      : Gate(all: GateList(gates: leaves));
}

Gate? bluetoothGateFromDraft(RuleDraft draft) {
  if (draft.bluetoothDeviceIds.isEmpty) return null;
  final want = draft.bluetoothMode == BluetoothRuleMode.connectedAny;
  final failClosed = draft.bluetoothFailClosed;
  final sorted = draft.bluetoothDeviceIds.toList()..sort();
  final leaves = <Gate>[
    for (final id in sorted)
      _ctxBoolGate(signalBluetoothConnected, id, want, failClosed),
  ];
  if (leaves.length == 1) return leaves.single;
  return want
      ? Gate(any: GateList(gates: leaves))
      : Gate(all: GateList(gates: leaves));
}

LocationGateMatch? extractLocationGate(Gate gate) {
  final children = _groupChildren(gate);
  if (children == null || children.isEmpty) return null;
  final isAny = gate.whichKind() == Gate_Kind.any;
  final isAll = gate.whichKind() == Gate_Kind.all;
  final placeIds = <String>{};
  LocationRuleMode? mode;
  var dwell = 30;
  var failClosed = false;
  for (final child in children) {
    if (child.whichKind() != Gate_Kind.signal) return null;
    final s = child.signal;
    if (s.extensionId != contextExtensionId || s.key.isEmpty) return null;
    failClosed = failClosed || s.whenMissing;
    if (s.signalId == signalInsidePlace) {
      if (!s.hasComparison() ||
          s.comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
          !s.comparison.operand.hasBoolValue()) {
        return null;
      }
      final leafMode = s.comparison.operand.boolValue
          ? LocationRuleMode.insideAny
          : LocationRuleMode.outsideAll;
      if (isAny && leafMode != LocationRuleMode.insideAny) return null;
      if (isAll && leafMode != LocationRuleMode.outsideAll) return null;
      if (mode != null && mode != leafMode) return null;
      mode = leafMode;
      placeIds.add(s.key);
    } else if (s.signalId == signalPlaceDwellMinutesToday) {
      if (isAny) return null;
      if (!s.hasComparison() ||
          s.comparison.op != ComparisonOp.COMPARISON_OP_LT ||
          !s.comparison.operand.hasIntValue()) {
        return null;
      }
      if (mode != null && mode != LocationRuleMode.dwellGoal) return null;
      mode = LocationRuleMode.dwellGoal;
      dwell = s.comparison.operand.intValue.toInt().clamp(5, 180);
      placeIds.add(s.key);
    } else {
      return null;
    }
  }
  if (mode == null || placeIds.isEmpty) return null;
  return LocationGateMatch(
    placeIds: placeIds,
    mode: mode,
    dwellMinutes: dwell,
    failClosed: failClosed,
  );
}

NetworkGateMatch? extractNetworkGate(Gate gate) {
  final children = _groupChildren(gate);
  if (children == null || children.isEmpty) return null;
  final isAny = gate.whichKind() == Gate_Kind.any;
  final isAll = gate.whichKind() == Gate_Kind.all;
  final ids = <String>{};
  var unknownWifi = false;
  var offline = false;
  bool? want;
  var failClosed = false;
  for (final child in children) {
    if (child.whichKind() != Gate_Kind.signal) return null;
    final s = child.signal;
    if (s.extensionId != contextExtensionId) return null;
    if (!s.hasComparison() ||
        s.comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
        !s.comparison.operand.hasBoolValue()) {
      return null;
    }
    final b = s.comparison.operand.boolValue;
    if (isAny && !b) return null;
    if (isAll && b) return null;
    if (want != null && want != b) return null;
    want = b;
    failClosed = failClosed || s.whenMissing;
    if (s.signalId == signalNetworkConnected && s.key.isNotEmpty) {
      ids.add(s.key);
    } else if (s.signalId == signalUnknownWifi) {
      unknownWifi = true;
    } else if (s.signalId == signalNetworkOffline) {
      offline = true;
    } else {
      return null;
    }
  }
  if (want == null || (ids.isEmpty && !unknownWifi && !offline)) return null;
  return NetworkGateMatch(
    networkIds: ids,
    includeUnknownWifi: unknownWifi,
    includeOffline: offline,
    mode: want ? NetworkRuleMode.onAny : NetworkRuleMode.notOnAny,
    failClosed: failClosed,
  );
}

BluetoothGateMatch? extractBluetoothGate(Gate gate) {
  final children = _groupChildren(gate);
  if (children == null || children.isEmpty) return null;
  final isAny = gate.whichKind() == Gate_Kind.any;
  final isAll = gate.whichKind() == Gate_Kind.all;
  final ids = <String>{};
  bool? want;
  var failClosed = false;
  for (final child in children) {
    if (child.whichKind() != Gate_Kind.signal) return null;
    final s = child.signal;
    if (s.extensionId != contextExtensionId ||
        s.signalId != signalBluetoothConnected ||
        s.key.isEmpty) {
      return null;
    }
    if (!s.hasComparison() ||
        s.comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
        !s.comparison.operand.hasBoolValue()) {
      return null;
    }
    final b = s.comparison.operand.boolValue;
    if (isAny && !b) return null;
    if (isAll && b) return null;
    if (want != null && want != b) return null;
    want = b;
    failClosed = failClosed || s.whenMissing;
    ids.add(s.key);
  }
  if (want == null || ids.isEmpty) return null;
  return BluetoothGateMatch(
    deviceIds: ids,
    mode: want
        ? BluetoothRuleMode.connectedAny
        : BluetoothRuleMode.disconnectedAll,
    failClosed: failClosed,
  );
}

List<Gate>? _groupChildren(Gate gate) => switch (gate.whichKind()) {
  Gate_Kind.signal => [gate],
  Gate_Kind.all => gate.all.gates,
  Gate_Kind.any => gate.any.gates,
  _ => null,
};

Gate _ctxBoolGate(String signalId, String key, bool value, bool whenMissing) {
  return Gate(
    signal: SignalGate(
      extensionId: contextExtensionId,
      signalId: signalId,
      key: key,
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_EQ,
        operand: Value(boolValue: value),
      ),
      whenMissing: whenMissing,
    ),
  );
}

Gate _ctxIntLtGate(String signalId, String key, int value, bool whenMissing) {
  return Gate(
    signal: SignalGate(
      extensionId: contextExtensionId,
      signalId: signalId,
      key: key,
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_LT,
        operand: Value(intValue: Int64(value)),
      ),
      whenMissing: whenMissing,
    ),
  );
}
