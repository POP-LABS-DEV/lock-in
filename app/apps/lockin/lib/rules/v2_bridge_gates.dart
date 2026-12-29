import 'dart:convert';

import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'calendar_gate.dart';
import 'context_gates.dart';
import 'days.dart';
import 'driving_gate.dart' hide drivingExtensionId;
import 'health_connect_gate.dart';
import 'save_flow.dart';
import 'wearable_gate.dart';

const v2DownloadExtension = 'lock-in.extension.download_protection';

/// Compiles a single condition or detect-gate [FlowNode] into a protobuf [Gate].
Gate? gateFromConditionNode(
  FlowNode node, {
  bool forceQuotaCounted = false,
  required SelectorRef Function(BasicTargetItem target) selectorOf,
}) {
  final failClosed = (node.params['failClosed'] as bool?) ?? false;
  switch (node.kind) {
    case FlowNodeKind.schedule:
      final rawWins = node.params['windows'];
      final windows = <WeeklyWindow>[];
      if (rawWins is List && rawWins.isNotEmpty) {
        for (final item in rawWins) {
          if (item is! Map) continue;
          final s = (item['startMinute'] as int?) ?? 21 * 60;
          final e = (item['endMinute'] as int?) ?? 7 * 60;
          final d =
              ((item['days'] as List?)?.cast<int>() ??
                      const [0, 1, 2, 3, 4, 5, 6])
                  .toSet();
          windows.add(
            WeeklyWindow(days: dayValues(d), startMinute: s, endMinute: e),
          );
        }
      }
      if (windows.isEmpty) {
        final s = (node.params['startMinute'] as int?) ?? 21 * 60;
        final e = (node.params['endMinute'] as int?) ?? 7 * 60;
        final d =
            ((node.params['days'] as List?)?.cast<int>() ??
                    const [0, 1, 2, 3, 4, 5, 6])
                .toSet();
        windows.add(
          WeeklyWindow(days: dayValues(d), startMinute: s, endMinute: e),
        );
      }
      return Gate(schedule: ScheduleGate(windows: windows));

    case FlowNodeKind.usageQuota:
      final goal = node.params['direction'] == 'goal';
      final metric = (node.params['metric'] as String?) ?? 'minutes';
      final limitMinutes = (node.params['limitMinutes'] as int?) ?? 30;
      final window = (node.params['window'] as String?) ?? 'day';
      final rollingMinutes = (node.params['rollingMinutes'] as int?) ?? 60;
      final perApp = node.params['perApp'] == true;
      final countMedia = node.params['countMedia'] == true;
      final counted = goal
          ? countedTargetsFromParams(node.params)
          : (forceQuotaCounted
                ? targetMetaFromParams(
                    node.params,
                    fallbackLabels: node.targets,
                  )
                : const <BasicTargetItem>[]);
      final minutes = goal || metric != 'opens';
      final win = switch (window) {
        'hour' => QuotaWindow.QUOTA_WINDOW_HOUR,
        'rolling' => QuotaWindow.QUOTA_WINDOW_ROLLING,
        _ => QuotaWindow.QUOTA_WINDOW_DAY,
      };
      final media = countMedia && minutes;
      final day = win == QuotaWindow.QUOTA_WINDOW_DAY;
      return Gate(
        quota: QuotaGate(
          metric: minutes
              ? QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES
              : QuotaMetric.QUOTA_METRIC_OPENS,
          window: win,
          rollingMinutes: win == QuotaWindow.QUOTA_WINDOW_ROLLING
              ? rollingMinutes.clamp(15, 360)
              : 0,
          limit: Int64(limitMinutes.clamp(1, 1440)),
          direction: goal
              ? QuotaDirection.QUOTA_DIRECTION_NOT_REACHED
              : QuotaDirection.QUOTA_DIRECTION_REACHED,
          countMedia: media,
          pool: !media && day && perApp
              ? QuotaPool.QUOTA_POOL_PER_TARGET
              : QuotaPool.QUOTA_POOL_UNSPECIFIED,
          counted: [for (final t in counted) selectorOf(t)],
        ),
      );

    case FlowNodeKind.cooldown:
      return Gate(
        cooldown: CooldownGate(
          useMinutes: ((node.params['useMinutes'] as int?) ?? 20).clamp(1, 720),
          waitMinutes: ((node.params['restMinutes'] as int?) ?? 10).clamp(
            1,
            1440,
          ),
        ),
      );

    case FlowNodeKind.profile:
      final pid = (node.params['profileId'] as String?) ?? '';
      if (pid.isEmpty) return null;
      return Gate(profile: ProfileGate(profileId: pid));

    case FlowNodeKind.lychnikon:
      final routines =
          ((node.params['routines'] as List?)?.cast<String>() ?? ['morning'])
              .toSet();
      final rawMode = node.params['matchMode'] as String?;
      final penaltyFlag = (node.params['penaltyEnabled'] as bool?) ?? false;
      final incomplete = rawMode == 'missed' ? false : true;
      final penalty = switch (rawMode) {
        'missed' => true,
        'both' => true,
        'incomplete' => false,
        _ => penaltyFlag,
      };
      final days = ((node.params['penaltyDays'] as int?) ?? 1).clamp(1, 14);
      return lychnikonGate(
        routines: routines,
        incompleteEnabled: incomplete,
        penaltyEnabled: penalty,
        penaltyDays: days,
        failClosed: failClosed,
      );

    case FlowNodeKind.healthConnect:
      final rawChecks = (node.params['calorieChecks'] as List?) ?? const [];
      final checks = <CalorieRangeCheck>[
        for (final item in rawChecks)
          if (item is Map)
            CalorieRangeCheck(
              metric: (item['metric'] as String?) ?? 'active',
              windowDays: (item['windowDays'] as int?) ?? 1,
              minKcal: item['minKcal'] as int?,
              maxKcal: item['maxKcal'] as int?,
            ),
      ];
      return healthConnectGateFromDraft(
        RuleDraft(
          healthCalorieChecks: checks,
          healthMaxDaysSinceWorkout: node.params['maxDaysSinceWorkout'] as int?,
          healthFailClosed: failClosed,
        ),
      );

    case FlowNodeKind.wearable:
      return wearableGateFromDraft(
        RuleDraft(
          wearableMinBpm: node.params['minBpm'] as int?,
          wearableWindowMinutes: (node.params['windowMinutes'] as int?) ?? 60,
          wearableFailClosed: failClosed,
        ),
      );

    case FlowNodeKind.calendar:
      return calendarGateFromDraft(
        RuleDraft(
          calendarGapMinutes: node.params['gapMinutes'] as int?,
          calendarUnloggedMinutes: node.params['unloggedMinutes'] as int?,
          calendarFailClosed: failClosed,
        ),
      );

    case FlowNodeKind.drivingSpeed:
      return drivingGateFromDraft(
        RuleDraft(
          drivingWarnHoldS: node.params['warnHoldS'] as int?,
          drivingPunishHoldS: (node.params['punishHoldS'] as int?) ?? 15,
          drivingUseCap: (node.params['useCap'] as bool?) ?? true,
          drivingUseLimit: (node.params['useLimit'] as bool?) ?? true,
          drivingFailClosed: failClosed,
        ),
      );

    case FlowNodeKind.downloadProtection:
      final parts = <Gate>[];
      if ((node.params['riskyPresent'] as bool?) ?? true) {
        parts.add(
          Gate(
            signal: SignalGate(
              extensionId: v2DownloadExtension,
              signalId: 'risky_present',
              whenMissing: failClosed,
              comparison: Comparison(
                op: ComparisonOp.COMPARISON_OP_EQ,
                operand: Value(boolValue: true),
              ),
            ),
          ),
        );
      }
      final unrev = (node.params['unreviewedMin'] as int?) ?? 0;
      if (unrev > 0) {
        parts.add(
          Gate(
            signal: SignalGate(
              extensionId: v2DownloadExtension,
              signalId: 'unreviewed_count',
              whenMissing: failClosed,
              comparison: Comparison(
                op: ComparisonOp.COMPARISON_OP_GE,
                operand: Value(intValue: Int64(unrev)),
              ),
            ),
          ),
        );
      }
      if (parts.isEmpty) return null;
      return parts.length == 1
          ? parts.single
          : Gate(any: GateList(gates: parts));

    case FlowNodeKind.contextPlace:
      final placeIds =
          ((node.params['placeIds'] as List?)?.cast<String>() ?? const [])
              .toSet();
      final locMode = switch (node.params['locationMode']) {
        'outsideAll' => LocationRuleMode.outsideAll,
        'dwellGoal' => LocationRuleMode.dwellGoal,
        _ => LocationRuleMode.insideAny,
      };
      return locationGateFromDraft(
        RuleDraft(
          locationPlaceIds: placeIds,
          locationMode: locMode,
          locationDwellMinutes: (node.params['dwellMinutes'] as int?) ?? 30,
          locationFailClosed:
              (node.params['locationFailClosed'] as bool?) ?? failClosed,
        ),
      );

    case FlowNodeKind.contextNetwork:
      final netIds =
          ((node.params['networkIds'] as List?)?.cast<String>() ?? const [])
              .toSet();
      return networkGateFromDraft(
        RuleDraft(
          networkIds: netIds,
          networkIncludeUnknownWifi:
              (node.params['includeUnknownWifi'] as bool?) ?? false,
          networkIncludeOffline:
              (node.params['includeOffline'] as bool?) ?? false,
          networkMode: node.params['networkMode'] == 'notOnAny'
              ? NetworkRuleMode.notOnAny
              : NetworkRuleMode.onAny,
          networkFailClosed:
              (node.params['networkFailClosed'] as bool?) ?? failClosed,
        ),
      );

    case FlowNodeKind.contextBluetooth:
      final btIds =
          ((node.params['deviceIds'] as List?)?.cast<String>() ?? const [])
              .toSet();
      return bluetoothGateFromDraft(
        RuleDraft(
          bluetoothDeviceIds: btIds,
          bluetoothMode: node.params['bluetoothMode'] == 'connectedAny'
              ? BluetoothRuleMode.connectedAny
              : BluetoothRuleMode.disconnectedAll,
          bluetoothFailClosed:
              (node.params['bluetoothFailClosed'] as bool?) ?? true,
        ),
      );

    case FlowNodeKind.extensionSignal:
      return signalGateFromParams(node.params);

    default:
      return null;
  }
}

/// Builds a generic [Gate] from an `extensionSignal` or `clearGate` param map.
Gate? signalGateFromParams(Map<Object?, Object?> params) {
  final extId = (params['extensionId'] as String?) ?? '';
  final sigId = (params['signalId'] as String?) ?? '';
  if (extId.isEmpty || sigId.isEmpty) return null;
  final key = (params['key'] as String?) ?? '';
  final valueType = (params['valueType'] as String?) ?? 'bool';
  final opStr = (params['op'] as String?) ?? 'eq';
  final rawVal = params['value'];
  final failClosed = (params['failClosed'] as bool?) ?? false;

  final op = switch (opStr) {
    'ne' => ComparisonOp.COMPARISON_OP_NE,
    'lt' => ComparisonOp.COMPARISON_OP_LT,
    'le' => ComparisonOp.COMPARISON_OP_LE,
    'gt' => ComparisonOp.COMPARISON_OP_GT,
    'ge' => ComparisonOp.COMPARISON_OP_GE,
    _ => ComparisonOp.COMPARISON_OP_EQ,
  };
  final operand = switch (valueType) {
    'int' => Value(
      intValue: Int64(
        rawVal is int ? rawVal : (int.tryParse('${rawVal ?? 0}') ?? 0),
      ),
    ),
    'double' => Value(
      doubleValue: rawVal is num
          ? rawVal.toDouble()
          : (double.tryParse('${rawVal ?? 0}') ?? 0.0),
    ),
    'string' => Value(stringValue: '${rawVal ?? ''}'),
    _ => Value(boolValue: rawVal != false && '$rawVal' != 'false'),
  };
  return Gate(
    signal: SignalGate(
      extensionId: extId,
      signalId: sigId,
      key: key,
      whenMissing: failClosed,
      comparison: Comparison(op: op, operand: operand),
    ),
  );
}

/// Compiles the DAG upstream of [punishId] into a nested [Gate] tree,
/// properly honoring `logicAll`, `logicAny`, `logicNot`, and multiple branches.
Gate? compileUpstreamGateForNode(
  RuleFlowGraph graph,
  String targetId, {
  FlowEdgeKind edgeKind = FlowEdgeKind.trigger,
  required bool forceQuotaCounted,
  required SelectorRef Function(BasicTargetItem target) selectorOf,
}) {
  final visited = <String>{};

  Gate? evalNode(String id) {
    if (!visited.add(id)) return null;
    final node = graph.nodeById(id);
    if (node == null || node.disabled) {
      visited.remove(id);
      return null;
    }
    final incoming = graph.edges
        .where((e) => e.toId == id && e.kind == FlowEdgeKind.trigger)
        .map((e) => e.fromId)
        .toList();
    final upGates = <Gate>[];
    for (final srcId in incoming) {
      final g = evalNode(srcId);
      if (g != null) upGates.add(g);
    }
    visited.remove(id);

    switch (node.kind) {
      case FlowNodeKind.logicAll:
        if (upGates.isEmpty) return null;
        return upGates.length == 1
            ? upGates.single
            : Gate(all: GateList(gates: upGates));
      case FlowNodeKind.logicAny:
        if (upGates.isEmpty) return null;
        return upGates.length == 1
            ? upGates.single
            : Gate(any: GateList(gates: upGates));
      case FlowNodeKind.logicNot:
        if (upGates.isEmpty) return null;
        final inner = upGates.length == 1
            ? upGates.single
            : Gate(all: GateList(gates: upGates));
        return Gate(negate: inner);
      default:
        final own = gateFromConditionNode(
          node,
          forceQuotaCounted: forceQuotaCounted,
          selectorOf: selectorOf,
        );
        if (own == null) {
          if (upGates.isEmpty) return null;
          return upGates.length == 1
              ? upGates.single
              : Gate(all: GateList(gates: upGates));
        }
        if (upGates.isEmpty) return own;
        return Gate(all: GateList(gates: [...upGates, own]));
    }
  }

  final directInputs = graph.edges
      .where((e) => e.toId == targetId && e.kind == edgeKind)
      .map((e) => e.fromId)
      .toList();
  final collected = <Gate>[];
  for (final srcId in directInputs) {
    final g = evalNode(srcId);
    if (g != null) collected.add(g);
  }
  if (collected.isEmpty) return null;
  if (collected.length == 1) return collected.single;
  return Gate(all: GateList(gates: collected));
}

/// Finds any `repeatHits` node wired upstream of [punishId] (or anywhere in graph).
FlowNode? findRepeatHitsForPunish(RuleFlowGraph graph, String punishId) {
  final visited = <String>{};
  FlowNode? walk(String id) {
    if (!visited.add(id)) return null;
    final node = graph.nodeById(id);
    if (node == null || node.disabled) return null;
    if (node.kind == FlowNodeKind.repeatHits) return node;
    for (final e in graph.edges) {
      if (e.toId == id && e.kind == FlowEdgeKind.trigger) {
        final found = walk(e.fromId);
        if (found != null) return found;
      }
    }
    return null;
  }

  return walk(punishId) ??
      graph.nodes
          .where((n) => !n.disabled && n.kind == FlowNodeKind.repeatHits)
          .firstOrNull;
}

/// Recognizes structured extension gates cleanly and extracts companion [FlowNode]s
/// without flattening genuine boolean logic (`ALL`/`ANY`/`NEGATE`) trees!
List<FlowNode> extractBasicCompanionsFromGate(Gate gate) {
  final out = <FlowNode>[];
  void visit(Gate g) {
    final structured = _tryMatchStructuredNode(g, 'comp_${out.length}');
    if (structured != null) {
      out.add(structured);
      return;
    }
    if (g.hasAll()) {
      for (final c in g.all.gates) {
        visit(c);
      }
      return;
    }
    if (g.hasAny()) {
      for (final c in g.any.gates) {
        visit(c);
      }
      return;
    }
    if (g.hasNegate()) {
      visit(g.negate);
      return;
    }
  }

  visit(gate);
  return out;
}

/// Hydrates a protobuf [Gate] tree into real [FlowNode]s + [FlowEdge]s preserving
/// nested `ALL`, `ANY`, and `NEGATE` logic blocks! Returns the output node ID.
String? hydrateGateTree(
  Gate gate, {
  required List<FlowNode> nodes,
  required List<FlowEdge> edges,
  required String upstreamId,
  required int Function() nextId,
}) {
  final structured = _tryMatchStructuredNode(gate, 'cond_${nextId()}');
  if (structured != null) {
    nodes.add(structured);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: structured.id));
    }
    return structured.id;
  }

  if (gate.hasSchedule() && gate.schedule.windows.isNotEmpty) {
    final node = _scheduleNodeFromGate(gate.schedule, 'cond_sched_${nextId()}');
    nodes.add(node);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
    }
    return node.id;
  }

  if (gate.hasQuota()) {
    final node = _quotaNodeFromGate(gate.quota, 'cond_quota_${nextId()}');
    nodes.add(node);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
    }
    return node.id;
  }

  if (gate.hasCooldown()) {
    final node = FlowNode(
      id: 'cond_cd_${nextId()}',
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.cooldown,
      title: 'Cooldown',
      summary:
          '${gate.cooldown.waitMinutes}m rest after ${gate.cooldown.useMinutes}m use',
      params: {
        'useMinutes': gate.cooldown.useMinutes,
        'restMinutes': gate.cooldown.waitMinutes,
      },
    );
    nodes.add(node);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
    }
    return node.id;
  }

  if (gate.hasProfile()) {
    final node = FlowNode(
      id: 'cond_prof_${nextId()}',
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.profile,
      title: 'Profile Active',
      summary: 'Profile: ${gate.profile.profileId}',
      params: {'profileId': gate.profile.profileId},
    );
    nodes.add(node);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
    }
    return node.id;
  }

  if (gate.hasNegate()) {
    final childOut = hydrateGateTree(
      gate.negate,
      nodes: nodes,
      edges: edges,
      upstreamId: upstreamId,
      nextId: nextId,
    );
    final notNode = FlowNode(
      id: 'logic_not_${nextId()}',
      category: FlowNodeCategory.logic,
      kind: FlowNodeKind.logicNot,
      title: 'NOT (Invert)',
      summary: 'Inverts upstream condition',
    );
    nodes.add(notNode);
    if (childOut != null) {
      edges.add(FlowEdge(fromId: childOut, toId: notNode.id));
    }
    return notNode.id;
  }

  if (gate.hasAll() || gate.hasAny()) {
    final isAny = gate.hasAny();
    final rawChildren = isAny ? gate.any.gates : gate.all.gates;
    final children = <Gate>[];
    void flattenSameOp(List<Gate> items) {
      for (final item in items) {
        final isSameOp = isAny ? item.hasAny() : item.hasAll();
        if (isSameOp && _tryMatchStructuredNode(item, '_probe') == null) {
          flattenSameOp(isAny ? item.any.gates : item.all.gates);
        } else {
          children.add(item);
        }
      }
    }

    flattenSameOp(rawChildren);
    if (children.isEmpty) return null;
    if (children.length == 1) {
      return hydrateGateTree(
        children.single,
        nodes: nodes,
        edges: edges,
        upstreamId: upstreamId,
        nextId: nextId,
      );
    }
    final childOutputs = <String>[];
    for (final c in children) {
      final outId = hydrateGateTree(
        c,
        nodes: nodes,
        edges: edges,
        upstreamId: upstreamId,
        nextId: nextId,
      );
      if (outId != null) childOutputs.add(outId);
    }
    if (childOutputs.isEmpty) return null;
    if (childOutputs.length == 1) return childOutputs.single;
    final logicNode = FlowNode(
      id: 'logic_${isAny ? 'any' : 'all'}_${nextId()}',
      category: FlowNodeCategory.logic,
      kind: isAny ? FlowNodeKind.logicAny : FlowNodeKind.logicAll,
      title: isAny ? 'ANY (OR)' : 'ALL (AND)',
      summary: isAny ? 'Any upstream triggers' : 'Every upstream must match',
    );
    nodes.add(logicNode);
    for (final cid in childOutputs) {
      edges.add(FlowEdge(fromId: cid, toId: logicNode.id));
    }
    return logicNode.id;
  }

  if (gate.hasSignal()) {
    final node = _genericSignalNode(gate.signal, 'cond_sig_${nextId()}');
    if (node != null) {
      nodes.add(node);
      if (upstreamId.isNotEmpty) {
        edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
      }
      return node.id;
    }
  }
  return null;
}

FlowNode? _tryMatchStructuredNode(Gate gate, String id) {
  final lych = extractLychnikonGate(gate);
  if (lych != null) {
    final modeStr = !lych.incompleteEnabled
        ? 'missed'
        : (lych.penaltyEnabled ? 'both' : 'incomplete');
    final names = [
      for (final cat in lychnikonRoutinesCatalog)
        if (lych.routines.contains(cat.id)) cat.label,
    ];
    final label = names.isEmpty ? lych.routines.join(', ') : names.join(', ');
    final summary = switch (modeStr) {
      'missed' => '$label · Missed (${lych.penaltyDays}d)',
      'both' => '$label incomplete or missed (${lych.penaltyDays}d)',
      _ => '$label incomplete',
    };
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.lychnikon,
      title: 'Lychnikon',
      summary: summary,
      extensionId: lychnikonExtensionId,
      extensionLabel: 'Lychnikon',
      params: {
        'routines': lych.routines.toList(),
        'matchMode': modeStr,
        'penaltyEnabled': lych.penaltyEnabled,
        'penaltyDays': lych.penaltyDays,
        'failClosed': lych.failClosed,
      },
    );
  }

  final health = extractHealthConnectGate(gate);
  if (health != null) {
    final parts = <String>[
      if (health.maxDaysSinceWorkout != null)
        'No workout > ${health.maxDaysSinceWorkout}d',
      if (health.checks.isNotEmpty) '${health.checks.length} calorie checks',
    ];
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.healthConnect,
      title: 'Health Connect',
      summary: parts.isEmpty ? 'Fitness gate' : parts.join(' · '),
      extensionId: healthConnectExtensionId,
      extensionLabel: 'Health',
      params: {
        'maxDaysSinceWorkout': health.maxDaysSinceWorkout,
        'calorieChecks': [
          for (final c in health.checks)
            {
              'metric': c.metric,
              'windowDays': c.windowDays,
              'minKcal': c.minKcal,
              'maxKcal': c.maxKcal,
            },
        ],
        'failClosed': health.failClosed,
      },
    );
  }

  final cal = extractCalendarGate(gate);
  if (cal != null) {
    final parts = <String>[
      if (cal.gapMinutes != null) 'Gap ≥ ${cal.gapMinutes}m',
      if (cal.unloggedMinutes != null) 'Unlogged ≥ ${cal.unloggedMinutes}m',
    ];
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.calendar,
      title: 'Calendar',
      summary: parts.join(' · '),
      extensionId: calendarExtensionId,
      extensionLabel: 'Calendar',
      params: {
        'gapMinutes': cal.gapMinutes,
        'unloggedMinutes': cal.unloggedMinutes,
        'failClosed': cal.failClosed,
      },
    );
  }

  final wear = extractWearableGate(gate);
  if (wear != null) {
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.wearable,
      title: 'Wearable',
      summary: 'HR < ${wear.minBpm} BPM (${wear.windowMinutes}m)',
      extensionId: wearableExtensionId,
      extensionLabel: 'Wearable',
      params: {
        'minBpm': wear.minBpm,
        'windowMinutes': wear.windowMinutes,
        'failClosed': wear.failClosed,
      },
    );
  }

  final drv = extractDrivingGate(gate);
  if (drv != null) {
    final parts = <String>[
      if (drv.useLimit) 'road limit',
      if (drv.useCap) 'speed cap',
      if (drv.punishHoldS != null) '${drv.punishHoldS}s',
    ];
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.drivingSpeed,
      title: 'Driving Speed',
      summary: parts.isEmpty ? 'Over limit' : 'Over ${parts.join(' · ')}',
      extensionId: drivingExtensionId,
      extensionLabel: 'Driving',
      params: {
        'useCap': drv.useCap,
        'useLimit': drv.useLimit,
        'warnHoldS': drv.warnHoldS,
        'punishHoldS': drv.punishHoldS ?? 15,
        'failClosed': drv.failClosed,
      },
    );
  }

  final dl = _extractDownloadGate(gate);
  if (dl != null) {
    final parts = <String>[
      if (dl.risky) 'Flagged/risky file',
      if (dl.unreviewedMin > 0) '≥ ${dl.unreviewedMin} unreviewed',
    ];
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.downloadProtection,
      title: 'Download Protection',
      summary: parts.isEmpty ? 'Watcher active' : parts.join(' · '),
      extensionId: v2DownloadExtension,
      extensionLabel: 'Downloads',
      params: {
        'riskyPresent': dl.risky,
        'unreviewedMin': dl.unreviewedMin,
        'failClosed': dl.failClosed,
      },
    );
  }

  final loc = extractLocationGate(gate);
  if (loc != null) {
    final modeStr = switch (loc.mode) {
      LocationRuleMode.outsideAll => 'outsideAll',
      LocationRuleMode.dwellGoal => 'dwellGoal',
      LocationRuleMode.insideAny => 'insideAny',
    };
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.contextPlace,
      title: 'Location / Places',
      summary: '${loc.placeIds.length} places',
      extensionId: contextExtensionId,
      params: {
        'placeIds': loc.placeIds.toList(),
        'locationMode': modeStr,
        'dwellMinutes': loc.dwellMinutes,
        'locationFailClosed': loc.failClosed,
      },
    );
  }

  final net = extractNetworkGate(gate);
  if (net != null) {
    final parts = <String>[
      if (net.networkIds.isNotEmpty) '${net.networkIds.length} networks',
      if (net.includeUnknownWifi) 'Unknown Wi-Fi',
      if (net.includeOffline) 'Offline',
    ];
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.contextNetwork,
      title: 'Wi-Fi / Network',
      summary: parts.isEmpty ? 'Networks' : parts.join(' · '),
      extensionId: contextExtensionId,
      params: {
        'networkIds': net.networkIds.toList(),
        'includeUnknownWifi': net.includeUnknownWifi,
        'includeOffline': net.includeOffline,
        'networkMode': net.mode == NetworkRuleMode.notOnAny
            ? 'notOnAny'
            : 'onAny',
        'networkFailClosed': net.failClosed,
      },
    );
  }

  final bt = extractBluetoothGate(gate);
  if (bt != null) {
    return FlowNode(
      id: id,
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.contextBluetooth,
      title: 'Bluetooth Device',
      summary: '${bt.deviceIds.length} Bluetooth',
      extensionId: contextExtensionId,
      params: {
        'deviceIds': bt.deviceIds.toList(),
        'bluetoothMode': bt.mode == BluetoothRuleMode.connectedAny
            ? 'connectedAny'
            : 'disconnectedAll',
        'bluetoothFailClosed': bt.failClosed,
      },
    );
  }

  return null;
}

({bool risky, int unreviewedMin, bool failClosed})? _extractDownloadGate(
  Gate gate,
) {
  final leaves = <SignalGate>[];
  if (gate.hasSignal()) {
    leaves.add(gate.signal);
  } else if (gate.hasAny()) {
    for (final c in gate.any.gates) {
      if (!c.hasSignal()) return null;
      leaves.add(c.signal);
    }
  } else {
    return null;
  }
  if (leaves.isEmpty) return null;
  var risky = false;
  var unrev = 0;
  var failClosed = false;
  for (final s in leaves) {
    if (s.extensionId != v2DownloadExtension) return null;
    failClosed = failClosed || s.whenMissing;
    if (s.signalId == 'risky_present' &&
        s.hasComparison() &&
        s.comparison.operand.hasBoolValue() &&
        s.comparison.operand.boolValue) {
      risky = true;
    } else if (s.signalId == 'unreviewed_count' &&
        s.hasComparison() &&
        s.comparison.operand.hasIntValue()) {
      unrev = s.comparison.operand.intValue.toInt();
    } else {
      return null;
    }
  }
  return (risky: risky, unreviewedMin: unrev, failClosed: failClosed);
}

FlowNode _scheduleNodeFromGate(ScheduleGate sched, String id) {
  final wins = <Map<String, Object?>>[
    for (final w in sched.windows)
      {
        'startMinute': w.startMinute,
        'endMinute': w.endMinute,
        'days': w.days.isEmpty
            ? [0, 1, 2, 3, 4, 5, 6]
            : (dayIndexes(w.days).toList()..sort()),
      },
  ];
  final first = wins.first;
  final s0 = first['startMinute'] as int;
  final e0 = first['endMinute'] as int;
  final d0 = first['days'] as List<int>;
  final summary = wins.length == 1
      ? '${minuteLabel(s0)} – ${minuteLabel(e0)}'
      : '${minuteLabel(s0)} – ${minuteLabel(e0)} (+${wins.length - 1} more)';
  return FlowNode(
    id: id,
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.schedule,
    title: 'Schedule',
    summary: summary,
    params: {'startMinute': s0, 'endMinute': e0, 'days': d0, 'windows': wins},
  );
}

FlowNode _quotaNodeFromGate(QuotaGate q, String id) {
  final goal = q.direction == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
  final mins = q.limit.toInt().clamp(1, 1440);
  final metric = !goal && q.metric == QuotaMetric.QUOTA_METRIC_OPENS
      ? 'opens'
      : 'minutes';
  final window = switch (q.window) {
    QuotaWindow.QUOTA_WINDOW_HOUR => 'hour',
    QuotaWindow.QUOTA_WINDOW_ROLLING => 'rolling',
    _ => 'day',
  };
  final rolling = q.rollingMinutes > 0 ? q.rollingMinutes.clamp(15, 360) : 60;
  final countMedia = q.countMedia && metric == 'minutes';
  final perApp =
      q.pool == QuotaPool.QUOTA_POOL_PER_TARGET &&
      window == 'day' &&
      !countMedia;
  final counted = [
    for (final sel in q.counted)
      BasicTargetItem(
        id: hostTargetKey(sel),
        label: sel.label.isNotEmpty ? sel.label : hostTargetKey(sel),
        kind: sel.kind.isNotEmpty ? sel.kind : 'app',
        extensionId: sel.extensionId.isNotEmpty ? sel.extensionId : null,
      ),
  ];
  final summary = BasicRuleModel(
    whenKind: goal ? BasicWhenKind.goal : BasicWhenKind.limit,
    limitMinutes: mins,
    quotaMetric: metric,
    quotaWindow: window,
    rollingMinutes: rolling,
    countedTargets: counted,
  ).quotaNodeSummary;
  return FlowNode(
    id: id,
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.usageQuota,
    title: goal ? 'Goal' : 'Usage Quota',
    summary: summary,
    targets: !goal && counted.isNotEmpty
        ? [for (final t in counted) t.label]
        : const [],
    params: {
      'limitMinutes': mins,
      'metric': metric,
      'window': window,
      'rollingMinutes': rolling,
      'direction': goal ? 'goal' : 'limit',
      'perApp': perApp,
      'countMedia': countMedia,
      if (goal) ...countedTargetParams(counted),
      if (!goal && counted.isNotEmpty) ...targetMetaParams(counted),
    },
  );
}

FlowNode? _genericSignalNode(SignalGate s, String id) {
  if (s.extensionId.isEmpty || s.signalId.isEmpty) return null;
  final op = switch (s.comparison.op) {
    ComparisonOp.COMPARISON_OP_NE => 'ne',
    ComparisonOp.COMPARISON_OP_LT => 'lt',
    ComparisonOp.COMPARISON_OP_LE => 'le',
    ComparisonOp.COMPARISON_OP_GT => 'gt',
    ComparisonOp.COMPARISON_OP_GE => 'ge',
    _ => 'eq',
  };
  String valueType = 'bool';
  Object value = true;
  if (s.hasComparison() && s.comparison.hasOperand()) {
    final operand = s.comparison.operand;
    if (operand.hasIntValue()) {
      valueType = 'int';
      value = operand.intValue.toInt();
    } else if (operand.hasDoubleValue()) {
      valueType = 'double';
      value = operand.doubleValue;
    } else if (operand.hasStringValue()) {
      valueType = 'string';
      value = operand.stringValue;
    } else if (operand.hasBoolValue()) {
      valueType = 'bool';
      value = operand.boolValue;
    }
  }
  return FlowNode(
    id: id,
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.extensionSignal,
    title: s.signalId,
    summary: '${s.signalId} $op $value',
    extensionId: s.extensionId,
    params: {
      'extensionId': s.extensionId,
      'signalId': s.signalId,
      'signalLabel': s.signalId,
      'valueType': valueType,
      'op': op,
      'value': value,
      'key': s.key,
      'failClosed': s.whenMissing,
    },
  );
}

/// Serializes full Advanced Flow canvas topology into `Flow.flow_layout_json`
/// (an EFFECT_NEUTRAL field) so node titles, wiring, and branches round-trip 100%.
String encodeFlowLayout(RuleFlowGraph graph) {
  final payload = {
    'v': 2,
    'nodes': [
      for (final n in graph.nodes)
        {
          'id': n.id,
          'category': n.category.name,
          'kind': n.kind.name,
          'title': n.title,
          'summary': n.summary,
          if (n.extensionId != null) 'extensionId': n.extensionId,
          if (n.extensionLabel != null) 'extensionLabel': n.extensionLabel,
          'matchDetectedTargets': n.matchDetectedTargets,
          'targets': n.targets,
          'surfaces': n.surfaces,
          'durationKind': n.duration.kind.name,
          'durationValue': n.duration.value,
          if (n.alarmConfig != null)
            'alarmConfig': {
              'toneId': n.alarmConfig!.toneId,
              'toneLabel': n.alarmConfig!.toneLabel,
              'isProtected': n.alarmConfig!.isProtected,
              'volumePercent': n.alarmConfig!.volumePercent,
              'repeatIntervalMinutes': n.alarmConfig!.repeatIntervalMinutes,
              'vibrate': n.alarmConfig!.vibrate,
            },
          if (n.redirectTarget != null)
            'redirectTarget': {
              'id': n.redirectTarget!.id,
              'label': n.redirectTarget!.label,
              'kind': n.redirectTarget!.kind,
              'extensionId': n.redirectTarget!.extensionId,
            },
          'stopMedia': n.stopMedia,
          'abandonAudioFocus': n.abandonAudioFocus,
          'disableNotifications': n.disableNotifications,
          'notifyBuddy': n.notifyBuddy,
          'intention': n.intention,
          if (n.disabled) 'disabled': true,
          'params': n.params,
        },
    ],
    'edges': [
      for (final e in graph.edges)
        {'fromId': e.fromId, 'toId': e.toId, 'kind': e.kind.name},
    ],
  };
  return jsonEncode(payload);
}

/// Restores saved canvas nodes + edges from `flow.flowLayoutJson`, if valid v2 JSON.
({List<FlowNode> nodes, List<FlowEdge> edges})? decodeFlowLayout(String raw) {
  if (raw.trim().isEmpty) return null;
  try {
    final decoded = jsonDecode(raw);
    if (decoded is! Map || decoded['v'] != 2) return null;
    final rawNodes = decoded['nodes'];
    final rawEdges = decoded['edges'];
    if (rawNodes is! List || rawEdges is! List) return null;
    final nodes = <FlowNode>[];
    for (final item in rawNodes) {
      if (item is! Map) continue;
      final cat = FlowNodeCategory.values
          .where((c) => c.name == item['category'])
          .firstOrNull;
      final kind = FlowNodeKind.values
          .where((k) => k.name == item['kind'])
          .firstOrNull;
      if (cat == null || kind == null) continue;
      final durKind =
          PunishmentDurationKind.values
              .where((d) => d.name == item['durationKind'])
              .firstOrNull ??
          PunishmentDurationKind.whileTriggered;
      final durVal = (item['durationValue'] as num?)?.toInt() ?? 0;
      AlarmAudioConfig? alarm;
      if (item['alarmConfig'] is Map) {
        final a = item['alarmConfig'] as Map;
        alarm = AlarmAudioConfig(
          toneId: '${a['toneId'] ?? 'morning_bell'}',
          toneLabel: '${a['toneLabel'] ?? 'Morning Bell (Default)'}',
          isProtected: a['isProtected'] != false,
          volumePercent: (a['volumePercent'] as num?)?.toInt() ?? 100,
          repeatIntervalMinutes:
              (a['repeatIntervalMinutes'] as num?)?.toInt() ?? 5,
          vibrate: a['vibrate'] != false,
        );
      }
      RedirectTarget? redirect;
      if (item['redirectTarget'] is Map) {
        final r = item['redirectTarget'] as Map;
        redirect = RedirectTarget(
          id: '${r['id'] ?? ''}',
          label: '${r['label'] ?? ''}',
          kind: '${r['kind'] ?? 'app'}',
          extensionId: '${r['extensionId'] ?? 'lockin.builtin.apps'}',
        );
      }
      nodes.add(
        FlowNode(
          id: '${item['id'] ?? ''}',
          category: cat,
          kind: kind,
          title: '${item['title'] ?? ''}',
          summary: '${item['summary'] ?? ''}',
          extensionId: item['extensionId'] as String?,
          extensionLabel: item['extensionLabel'] as String?,
          matchDetectedTargets: item['matchDetectedTargets'] == true,
          targets: [
            for (final t in (item['targets'] as List? ?? const [])) '$t',
          ],
          surfaces: [
            for (final s in (item['surfaces'] as List? ?? const [])) '$s',
          ],
          duration: PunishmentDuration(kind: durKind, value: durVal),
          alarmConfig: alarm,
          redirectTarget: redirect,
          stopMedia: item['stopMedia'] == true,
          abandonAudioFocus: item['abandonAudioFocus'] == true,
          disableNotifications: item['disableNotifications'] == true,
          notifyBuddy: item['notifyBuddy'] == true,
          intention: '${item['intention'] ?? ''}',
          disabled: item['disabled'] == true,
          params: item['params'] is Map
              ? Map<String, Object?>.from(item['params'] as Map)
              : const {},
        ),
      );
    }
    final edges = <FlowEdge>[];
    for (final item in rawEdges) {
      if (item is! Map) continue;
      final kind = item['kind'] == FlowEdgeKind.clear.name
          ? FlowEdgeKind.clear
          : FlowEdgeKind.trigger;
      edges.add(
        FlowEdge(
          fromId: '${item['fromId'] ?? ''}',
          toId: '${item['toId'] ?? ''}',
          kind: kind,
        ),
      );
    }
    return (nodes: nodes, edges: edges);
  } catch (_) {
    return null;
  }
}
