import '../../../../components/custom_value_slider.dart';
import '../../lychnikon_section.dart';
import '../../minute_label.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import 'flow_dsl_ast.dart';
import 'flow_dsl_lexer.dart';
import 'flow_dsl_parser.dart';
import 'flow_dsl_token.dart';

/// Result of parsing and compiling Lock-In Flow DSL into a [RuleFlowGraph].
class FlowDslParseResult {
  const FlowDslParseResult({this.graph, this.diagnostics = const []});

  final RuleFlowGraph? graph;
  final List<FlowDslDiagnostic> diagnostics;

  bool get isValid => graph != null && diagnostics.every((d) => d.isWarning);
}

const _scoreWords = <String>{
  'point',
  'points',
  'streak',
  'streaks',
  'score',
  'scores',
};

/// Parses, validates, and compiles Lock-In Flow DSL source into a [RuleFlowGraph].
FlowDslParseResult parseFlowDsl(String source, {String? preserveId}) {
  if (source.trim().isEmpty) {
    return const FlowDslParseResult(
      diagnostics: [
        FlowDslDiagnostic(
          line: 1,
          column: 1,
          offset: 0,
          length: 1,
          message: 'Flow code is empty.',
        ),
      ],
    );
  }
  if (source.length > 32 * 1024) {
    return const FlowDslParseResult(
      diagnostics: [
        FlowDslDiagnostic(
          line: 1,
          column: 1,
          offset: 0,
          length: 1,
          message: 'Flow code exceeds the 32 KiB limit.',
        ),
      ],
    );
  }
  try {
    final tokens = FlowDslLexer.tokenize(source);
    final ast = FlowDslParser(tokens).parseFlow();
    final compiler = _FlowDslCompiler(preserveId: preserveId);
    final graph = compiler.compile(ast);
    return FlowDslParseResult(graph: graph, diagnostics: compiler.diagnostics);
  } on DslParseException catch (e) {
    return FlowDslParseResult(diagnostics: [e.diagnostic]);
  }
}

class _FlowDslCompiler {
  _FlowDslCompiler({this.preserveId});

  final String? preserveId;
  final diagnostics = <FlowDslDiagnostic>[];
  final nodes = <FlowNode>[];
  final edges = <FlowEdge>[];
  var _seq = 1;

  String _id(String prefix) => '${prefix}_${_seq++}';

  RuleFlowGraph compile(DslFlowAst ast) {
    final detectIds = <String>[];
    for (final det in ast.detects) {
      switch (det) {
        case DslDetectTargets(:final targets):
          final items = [for (final t in targets) _toBasicTarget(t)];
          final labels = [for (final t in items) t.label];
          final surfs = [for (final t in items) ...t.selectedSurfaces];
          final id = _id('detect');
          nodes.add(
            FlowNode(
              id: id,
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.appOrSite,
              title: labels.isEmpty ? 'Select Trigger' : labels.join(', '),
              summary: labels.isEmpty
                  ? 'Tap to pick apps or sites'
                  : (surfs.isEmpty
                        ? 'Opened or active'
                        : 'Surfaces: ${surfs.join(', ')}'),
              targets: labels,
              surfaces: surfs,
              params: {'everythingMode': false, ...targetMetaParams(items)},
            ),
          );
          detectIds.add(id);
        case DslDetectEveryApp():
          final id = _id('detect');
          nodes.add(
            FlowNode(
              id: id,
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.appOrSite,
              title: 'Every App',
              summary: 'Any app opened',
              params: const {'everythingMode': true},
            ),
          );
          detectIds.add(id);
        case DslDetectQuota():
          final items = [for (final t in det.targets) _toBasicTarget(t)];
          final counted = [for (final t in det.counted) _toBasicTarget(t)];
          final labels = [for (final t in items) t.label];
          final id = _id('detect_quota');
          final summary = BasicRuleModel(
            whenKind: det.isGoal ? BasicWhenKind.goal : BasicWhenKind.limit,
            limitMinutes: det.limit,
            quotaMetric: det.isGoal ? 'minutes' : det.metric,
            quotaWindow: det.window,
            rollingMinutes: det.rollingMinutes,
            countedTargets: counted,
          ).quotaNodeSummary;
          nodes.add(
            FlowNode(
              id: id,
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.usageQuota,
              title: labels.isEmpty
                  ? (det.isGoal ? 'Goal' : 'Usage Quota')
                  : labels.join(', '),
              summary: summary,
              targets: labels,
              params: {
                'limitMinutes': det.limit,
                'metric': det.isGoal ? 'minutes' : det.metric,
                'window': det.window,
                'rollingMinutes': det.rollingMinutes,
                'direction': det.isGoal ? 'goal' : 'limit',
                'perApp': det.perApp,
                'countMedia': det.countMedia,
                ...countedTargetParams(counted),
                ...targetMetaParams(items),
              },
            ),
          );
          detectIds.add(id);
        case DslDetectVision():
          final id = _id('detect_vision');
          final cadence = det.sampleMs > 0
              ? ' · ${(det.sampleMs / 1000).round()}s check'
              : '';
          nodes.add(
            FlowNode(
              id: id,
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.screenVision,
              title: 'Adult Screen Check',
              summary: '${det.categories.join(', ')}$cadence',
              extensionId: 'lock-in.extension.vision.adult',
              extensionLabel: 'Vision',
              params: {
                'categories': det.categories,
                'sampleIntervalMs': det.sampleMs,
                'settleMs': det.settleMs,
                'falconsLine': det.marqo,
                'fiveClassLine': det.freepik,
              },
            ),
          );
          detectIds.add(id);
        case DslDetectKeywords():
          final id = _id('detect_kw');
          nodes.add(
            FlowNode(
              id: id,
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.keywords,
              title: 'Keywords',
              summary: det.words.length <= 3
                  ? det.words.join(', ')
                  : '${det.words.length} keywords',
              params: {
                'keywords': det.words,
                if (det.smartFilter) 'browserEnforcement': 'smart_filter',
                'scanScope': det.scope,
                'scanPackages': det.scanPackages,
                'exemptPackages': det.exemptPackages,
              },
            ),
          );
          detectIds.add(id);
      }
    }

    // Chain multiple detect nodes cleanly or keep a single detect upstream root.
    var upstreamId = '';
    for (final dId in detectIds) {
      if (upstreamId.isNotEmpty) {
        edges.add(FlowEdge(fromId: upstreamId, toId: dId));
      }
      upstreamId = dId;
    }

    if (ast.when != null) {
      final condOut = _compileExpr(ast.when!, upstreamId: upstreamId);
      if (condOut != null) upstreamId = condOut;
    }

    for (final br in ast.branches) {
      final pId = _id('punish');
      final pNode = _buildPunishNode(pId, br);
      nodes.add(pNode);

      var branchUpstream = upstreamId;
      if (br.when != null) {
        final trigOut = _compileExpr(br.when!, upstreamId: upstreamId);
        if (trigOut != null) branchUpstream = trigOut;
      }
      if (branchUpstream.isNotEmpty) {
        edges.add(FlowEdge(fromId: branchUpstream, toId: pId));
      }
      if (br.clearWhen != null) {
        final clearOut = _compileExpr(br.clearWhen!, upstreamId: '');
        if (clearOut != null) {
          edges.add(
            FlowEdge(fromId: clearOut, toId: pId, kind: FlowEdgeKind.clear),
          );
        }
      }
    }

    return RuleFlowGraph(
      id: (ast.id != null && ast.id!.isNotEmpty) ? ast.id! : (preserveId ?? ''),
      title: ast.title.trim().isEmpty ? 'Untitled Flow' : ast.title.trim(),
      enabled: ast.enabled,
      nodes: nodes,
      edges: edges,
      profileId: ast.profile,
      deviceScopeMode: ast.deviceScopeMode,
      deviceScopeIds: ast.deviceScopeIds,
      exceptions: [for (final ex in ast.exceptions) _toBasicTarget(ex)],
      domainAllowlistMode: ast.domainAllowlist,
      blockAtDns: ast.dnsBlock,
      missingInputPolicy: ast.missingInputPolicy,
      missingInputMaxAgeMs: ast.missingInputMaxAgeMs,
      explanationHeadline: ast.explanationHeadline,
      explanationDetail: ast.explanationDetail,
      explanationNext: ast.explanationNext,
      notifyBuddy: ast.notifyBuddy,
    );
  }

  String? _compileExpr(DslExprAst expr, {required String upstreamId}) {
    switch (expr) {
      case DslExprAnd(:final items):
        return _compileCombinator(items, isAny: false, upstreamId: upstreamId);
      case DslExprOr(:final items):
        return _compileCombinator(items, isAny: true, upstreamId: upstreamId);
      case DslExprNot(:final inner):
        final child = _compileExpr(inner, upstreamId: upstreamId);
        final id = _id('logic_not');
        nodes.add(
          FlowNode(
            id: id,
            category: FlowNodeCategory.logic,
            kind: FlowNodeKind.logicNot,
            title: 'NOT (Invert)',
            summary: 'Inverts upstream condition',
          ),
        );
        if (child != null) edges.add(FlowEdge(fromId: child, toId: id));
        return id;
      case DslExprCall():
        final node = _compileConditionCall(expr);
        if (node == null) return null;
        nodes.add(node);
        if (upstreamId.isNotEmpty) {
          edges.add(FlowEdge(fromId: upstreamId, toId: node.id));
        }
        return node.id;
    }
  }

  String? _compileCombinator(
    List<DslExprAst> items, {
    required bool isAny,
    required String upstreamId,
  }) {
    if (items.isEmpty) return null;
    if (items.length == 1) {
      return _compileExpr(items.single, upstreamId: upstreamId);
    }
    final outs = <String>[];
    for (final item in items) {
      final out = _compileExpr(item, upstreamId: upstreamId);
      if (out != null) outs.add(out);
    }
    if (outs.isEmpty) return null;
    if (outs.length == 1) return outs.single;
    final id = _id(isAny ? 'logic_any' : 'logic_all');
    nodes.add(
      FlowNode(
        id: id,
        category: FlowNodeCategory.logic,
        kind: isAny ? FlowNodeKind.logicAny : FlowNodeKind.logicAll,
        title: isAny ? 'ANY (OR)' : 'ALL (AND)',
        summary: isAny ? 'Any upstream triggers' : 'Every upstream must match',
      ),
    );
    for (final src in outs) {
      edges.add(FlowEdge(fromId: src, toId: id));
    }
    return id;
  }

  FlowNode? _compileConditionCall(DslExprCall call) {
    final args = call.args;
    switch (call.name) {
      case 'schedule':
        final daysArg = _findArg(args, 'days', 1);
        final days = daysArg == null
            ? const [0, 1, 2, 3, 4, 5, 6]
            : _parseDays(daysArg.value, call);
        final windows = <Map<String, Object?>>[];
        for (final arg in args) {
          if (arg.value is DslTimeRangeVal) {
            final tr = arg.value as DslTimeRangeVal;
            windows.add({
              'startMinute': tr.startMinute,
              'endMinute': tr.endMinute,
              'days': days,
            });
          }
        }
        if (windows.isEmpty) {
          _error(call, 'schedule(...) requires a time range like 20:00..06:00');
          return null;
        }
        final first = windows.first;
        final s0 = first['startMinute'] as int;
        final e0 = first['endMinute'] as int;
        final summary = windows.length == 1
            ? '${minuteLabel(s0)} – ${minuteLabel(e0)}'
            : '${minuteLabel(s0)} – ${minuteLabel(e0)} (+${windows.length - 1} more)';
        return FlowNode(
          id: _id('cond_sched'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.schedule,
          title: 'Schedule',
          summary: summary,
          params: {
            'startMinute': s0,
            'endMinute': e0,
            'days': days,
            'windows': windows,
          },
        );

      case 'cooldown':
        final useM = _argMinutes(args, 'use', 0) ?? 20;
        final restM =
            _argMinutes(args, 'rest', 1) ?? _argMinutes(args, 'wait', 1) ?? 10;
        return FlowNode(
          id: _id('cond_cd'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.cooldown,
          title: 'Cooldown',
          summary:
              '${formatMinutesShort(restM)} rest after ${formatMinutesShort(useM)} use',
          params: {'useMinutes': useM, 'restMinutes': restM},
        );

      case 'profile':
        final pid = _argString(args, 'id', 0) ?? '';
        if (pid.isEmpty) {
          _error(call, 'profile(...) requires a profile id');
          return null;
        }
        return FlowNode(
          id: _id('cond_prof'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.profile,
          title: 'Profile Active',
          summary: 'Profile: $pid',
          params: {'profileId': pid},
        );

      case 'quota':
        final mode = (_argString(args, 'mode', 0) ?? 'limit').toLowerCase();
        final goal = mode == 'goal' || _findArg(args, 'goal', 99) != null;
        final limit =
            _argMinutes(args, 'limit', 1) ??
            _argInt(args, 'limit', 1) ??
            _argMinutes(args, 'goal', 0) ??
            30;
        final metric = (_argString(args, 'metric', 2) ?? 'minutes')
            .toLowerCase();
        var window = 'day';
        var rolling = _argMinutes(args, 'rolling', 4) ?? 60;
        final wArg = _findArg(args, 'window', 3);
        if (wArg?.value is DslNestedCallVal) {
          final nc = wArg!.value as DslNestedCallVal;
          if (nc.name == 'rolling') {
            window = 'rolling';
            if (nc.args.isNotEmpty) {
              rolling = (_valMinutes(nc.args.first.value) ?? 60).clamp(15, 360);
            }
          }
        } else if (wArg?.value is String) {
          window = (wArg!.value as String).toLowerCase();
        }
        final perApp = _argBool(args, 'per_app') ?? false;
        final countMedia = _argBool(args, 'count_media') ?? false;
        final counted = <BasicTargetItem>[];
        final cArg = _findArg(args, 'counted', 99);
        if (cArg?.value is List) {
          for (final item in cArg!.value as List) {
            if (item is DslTargetAst) {
              counted.add(_toBasicTarget(item));
            } else if (item is String) {
              counted.add(BasicTargetItem(id: item, label: item));
            }
          }
        } else if (cArg?.value is DslTargetAst) {
          counted.add(_toBasicTarget(cArg!.value as DslTargetAst));
        } else if (cArg?.value is String) {
          final s = cArg!.value as String;
          counted.add(BasicTargetItem(id: s, label: s));
        }
        return FlowNode(
          id: _id('cond_quota'),
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.usageQuota,
          title: goal ? 'Goal' : 'Usage Quota',
          summary: BasicRuleModel(
            whenKind: goal ? BasicWhenKind.goal : BasicWhenKind.limit,
            limitMinutes: limit,
            quotaMetric: goal ? 'minutes' : metric,
            quotaWindow: window,
            rollingMinutes: rolling,
            countedTargets: counted,
          ).quotaNodeSummary,
          params: {
            'limitMinutes': limit,
            'metric': goal ? 'minutes' : metric,
            'window': window,
            'rollingMinutes': rolling,
            'direction': goal ? 'goal' : 'limit',
            'perApp': perApp,
            'countMedia': countMedia,
            ...countedTargetParams(counted),
          },
        );

      case 'lychnikon':
        final routines = _argStringList(args, 'routines', 0);
        final active = routines.isEmpty ? ['morning'] : routines;
        final rawMode = (_argString(args, 'mode', 1) ?? 'incomplete')
            .toLowerCase();
        final mode = rawMode == 'completed' ? 'done' : rawMode;
        final penaltyDays = (_argInt(args, 'penalty_days', 2) ?? 1).clamp(
          1,
          14,
        );
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        final names = [
          for (final cat in lychnikonRoutinesCatalog)
            if (active.contains(cat.id)) cat.label,
        ];
        final label = names.isEmpty ? active.join(', ') : names.join(', ');
        final summary = switch (mode) {
          'done' => '$label done',
          'missed' => '$label · Missed (${penaltyDays}d)',
          'both' => '$label incomplete or missed (${penaltyDays}d)',
          _ => '$label incomplete',
        };
        return FlowNode(
          id: _id('cond_lych'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.lychnikon,
          title: 'Lychnikon',
          summary: summary,
          extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
          extensionLabel: 'Lychnikon',
          params: {
            'routines': active,
            'matchMode': mode,
            'penaltyEnabled': mode != 'incomplete' && mode != 'done',
            'penaltyDays': penaltyDays,
            'failClosed': failClosed,
          },
        );

      case 'place':
        final ids = _argStringList(args, 'places', 0);
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        var mode = 'insideAny';
        var dwell = 30;
        final mArg = _findArg(args, 'mode', 1);
        if (mArg?.value is DslNestedCallVal) {
          final nc = mArg!.value as DslNestedCallVal;
          if (nc.name == 'dwell') {
            mode = 'dwellGoal';
            if (nc.args.isNotEmpty) {
              dwell = _valMinutes(nc.args.first.value) ?? 30;
            }
          }
        } else if (mArg != null) {
          final raw = '${mArg.value}'.toLowerCase();
          mode = switch (raw) {
            'outside' || 'outsideall' => 'outsideAll',
            'dwell' || 'dwellgoal' => 'dwellGoal',
            _ => 'insideAny',
          };
        }
        return FlowNode(
          id: _id('cond_place'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.contextPlace,
          title: 'Location / Places',
          summary: '${ids.length} ${ids.length == 1 ? 'place' : 'places'}',
          extensionId: 'lockin.builtin.context',
          params: {
            'placeIds': ids,
            'locationMode': mode,
            'dwellMinutes': dwell,
            'locationFailClosed': failClosed,
          },
        );

      case 'network':
        final ids = _argStringList(args, 'networks', 0);
        final mode = (_argString(args, 'mode', 1) ?? 'on').toLowerCase();
        final unknownWifi = _argBool(args, 'unknown_wifi') ?? false;
        final offline = _argBool(args, 'offline') ?? false;
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        return FlowNode(
          id: _id('cond_net'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.contextNetwork,
          title: 'Wi-Fi / Network',
          summary: ids.isEmpty ? 'Networks' : '${ids.length} networks',
          extensionId: 'lockin.builtin.context',
          params: {
            'networkIds': ids,
            'networkMode': mode == 'not_on' ? 'notOnAny' : 'onAny',
            'includeUnknownWifi': unknownWifi,
            'includeOffline': offline,
            'networkFailClosed': failClosed,
          },
        );

      case 'bluetooth':
        final ids = _argStringList(args, 'devices', 0);
        final mode = (_argString(args, 'mode', 1) ?? 'disconnected')
            .toLowerCase();
        final failClosed = _argBool(args, 'fail_closed') ?? true;
        return FlowNode(
          id: _id('cond_bt'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.contextBluetooth,
          title: 'Bluetooth Device',
          summary: '${ids.length} Bluetooth',
          extensionId: 'lockin.builtin.context',
          params: {
            'deviceIds': ids,
            'bluetoothMode': mode == 'connected'
                ? 'connectedAny'
                : 'disconnectedAll',
            'bluetoothFailClosed': failClosed,
          },
        );

      case 'driving':
        final useLimit = _argBool(args, 'use_limit') ?? true;
        final useCap = _argBool(args, 'use_cap') ?? true;
        final speedCap = _argInt(args, 'speed_cap', 99) ?? 120;
        final grace = _argInt(args, 'grace', 99) ?? 10;
        final hold = _argSeconds(args, 'hold') ?? 15;
        final warnHold = _argSeconds(args, 'warn_hold');
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        return FlowNode(
          id: _id('cond_drive'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.drivingSpeed,
          title: 'Driving Speed',
          summary: 'Over ${useLimit ? 'road limit' : 'speed cap'} · ${hold}s',
          extensionId: 'lock-in.extension.driving',
          extensionLabel: 'Driving',
          params: {
            'useLimit': useLimit,
            'useCap': useCap,
            'speedCapKmh': speedCap,
            'graceKmh': grace,
            'punishHoldS': hold,
            'warnHoldS': warnHold,
            'failClosed': failClosed,
          },
        );

      case 'downloads':
        final risky = _argBool(args, 'risky') ?? true;
        final unrev = _argInt(args, 'unreviewed_min', 99) ?? 1;
        final grace = _argSeconds(args, 'grace') ?? 0;
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        return FlowNode(
          id: _id('cond_dl'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.downloadProtection,
          title: 'Download Protection',
          summary: risky ? 'Flagged/risky file' : '≥ $unrev unreviewed',
          extensionId: 'lock-in.extension.download_protection',
          extensionLabel: 'Downloads',
          params: {
            'riskyPresent': risky,
            'unreviewedMin': unrev,
            'graceSeconds': grace,
            'failClosed': failClosed,
          },
        );

      case 'calendar':
        final gap = _argMinutes(args, 'gap', 99);
        final unlogged = _argMinutes(args, 'unlogged', 99);
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        final parts = <String>[
          if (gap != null) 'Gap ≥ ${gap}m',
          if (unlogged != null) 'Unlogged ≥ ${unlogged}m',
        ];
        return FlowNode(
          id: _id('cond_cal'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.calendar,
          title: 'Calendar',
          summary: parts.isEmpty ? 'Calendar gate' : parts.join(' · '),
          extensionId: 'lock-in.extension.calendar',
          extensionLabel: 'Calendar',
          params: {
            'gapMinutes': gap,
            'unloggedMinutes': unlogged,
            'failClosed': failClosed,
          },
        );

      case 'health':
        final maxDays = _argInt(args, 'max_days_without_workout', 0);
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        return FlowNode(
          id: _id('cond_health'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.healthConnect,
          title: 'Health Connect',
          summary: maxDays == null
              ? 'Fitness gate'
              : 'No workout > ${maxDays}d',
          extensionId: 'lock-in.extension.health_connect',
          extensionLabel: 'Health',
          params: {
            'maxDaysSinceWorkout': maxDays,
            'calorieChecks': const <Map<String, Object?>>[],
            'failClosed': failClosed,
          },
        );

      case 'wearable':
        final minBpm = _argInt(args, 'min_bpm', 0);
        final window = _argMinutes(args, 'window', 1) ?? 60;
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        return FlowNode(
          id: _id('cond_wear'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.wearable,
          title: 'Wearable',
          summary: minBpm == null
              ? 'Set HR threshold'
              : 'HR < $minBpm BPM (${window}m)',
          extensionId: 'lock-in.extension.wearable',
          extensionLabel: 'Wearable',
          params: {
            'minBpm': minBpm,
            'windowMinutes': window,
            'failClosed': failClosed,
          },
        );

      case 'repeat_hits':
        final from = (_argInt(args, 'from', 0) ?? 2).clamp(1, 100);
        var reset = 'day';
        var resetMin = 60;
        final rArg = _findArg(args, 'reset', 1);
        if (rArg?.value is DslNestedCallVal) {
          final nc = rArg!.value as DslNestedCallVal;
          if (nc.name == 'rolling') {
            reset = 'rolling';
            if (nc.args.isNotEmpty) {
              resetMin = (_valMinutes(nc.args.first.value) ?? 60).clamp(
                5,
                1440,
              );
            }
          }
        } else if (rArg != null) {
          final raw = '${rArg.value}'.toLowerCase();
          reset = raw == 'never'
              ? 'never'
              : (raw == 'rolling' ? 'rolling' : 'day');
        }
        final scopeRaw = _argString(args, 'scope', 2) ?? 'per_flow';
        final scope = scopeRaw == 'per_target' || scopeRaw == 'perTarget'
            ? 'perTarget'
            : 'perFlow';
        return FlowNode(
          id: _id('cond_rep'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.repeatHits,
          title: 'Repeat Hits',
          summary: 'Attempt ≥ $from · $reset',
          params: {
            'fromAttempt': from,
            'reset': reset,
            'resetMinutes': resetMin,
            'countScope': scope,
          },
        );

      case 'signal':
        final ext = _argString(args, 'ext', 0) ?? '';
        final sig = _argString(args, 'id', 1) ?? '';
        if (ext.isEmpty || sig.isEmpty) {
          _error(call, 'signal(...) requires extension_id and signal_id');
          return null;
        }
        if (_scoreWords.contains(sig.toLowerCase())) {
          _error(call, 'Rules cannot use points, streaks, or scores.');
          return null;
        }
        final key = _argString(args, 'key', 99) ?? '';
        final failClosed = _argBool(args, 'fail_closed') ?? false;
        final opRaw = (_argString(args, 'op', 99) ?? 'eq').toLowerCase();
        final op = switch (opRaw) {
          'ne' || '!=' => 'ne',
          'lt' || '<' => 'lt',
          'le' || '<=' => 'le',
          'gt' || '>' => 'gt',
          'ge' || '>=' => 'ge',
          _ => 'eq',
        };
        final valArg = _findArg(args, 'value', 99)?.value ?? true;
        final valueType = switch (valArg) {
          int _ => 'int',
          double _ => 'double',
          String _ => 'string',
          _ => 'bool',
        };
        return FlowNode(
          id: _id('cond_sig'),
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.extensionSignal,
          title: sig,
          summary: '$sig $op $valArg',
          extensionId: ext,
          params: {
            'extensionId': ext,
            'signalId': sig,
            'signalLabel': sig,
            'valueType': valueType,
            'op': op,
            'value': valArg,
            'key': key,
            'failClosed': failClosed,
          },
        );

      default:
        _error(call, "Unknown condition '${call.name}(...)'");
        return null;
    }
  }

  FlowNode _buildPunishNode(String id, DslThenBranchAst br) {
    final targetItems = [for (final t in br.targets) _toBasicTarget(t)];
    final labels = [for (final t in targetItems) t.label];
    final defaultTitle = switch (br.kind) {
      FlowNodeKind.blockScreen => 'Block Apps',
      FlowNodeKind.closeApp => 'Close App',
      FlowNodeKind.redirect => 'Redirect',
      FlowNodeKind.ringAlarm => 'Ring Alarm',
      FlowNodeKind.mindfulPause => 'Mindful Pause',
      FlowNodeKind.suspendApp => 'Suspend App',
      FlowNodeKind.stopMedia => 'Stop Media',
      FlowNodeKind.hideSurface => 'Hide Surface',
      FlowNodeKind.whyPrompt => 'Why Prompt',
      FlowNodeKind.timedDelay => 'Timed Delay',
      FlowNodeKind.displayFilter => 'Display Filter',
      FlowNodeKind.periodicPing => 'Periodic Ping',
      FlowNodeKind.notifyBuddy =>
        br.params['warnOnly'] == true && !br.notifyBuddy
            ? 'Warn'
            : 'Notify Buddy',
      _ => 'Punish',
    };
    final redirect = br.redirectTarget == null
        ? null
        : RedirectTarget(
            id: br.redirectTarget!.key,
            label: br.redirectTarget!.label,
            kind: br.redirectTarget!.kind,
            extensionId:
                br.redirectTarget!.extensionId ?? 'lockin.builtin.apps',
          );
    final summary = switch (br.kind) {
      FlowNodeKind.ringAlarm =>
        '${br.alarmConfig?.toneLabel ?? 'Morning Bell'} · ${br.duration.shortLabel}',
      FlowNodeKind.redirect =>
        'To ${redirect?.label ?? 'Pick app'} · ${br.duration.shortLabel}',
      _ =>
        '${br.matchDetected ? 'Detected items' : labels.join(', ')} · ${br.duration.shortLabel}',
    };
    return FlowNode(
      id: id,
      category: FlowNodeCategory.punish,
      kind: br.kind,
      title: (br.title != null && br.title!.trim().isNotEmpty)
          ? br.title!.trim()
          : defaultTitle,
      summary: summary,
      matchDetectedTargets: br.matchDetected,
      targets: labels,
      duration: br.duration,
      alarmConfig: br.alarmConfig,
      redirectTarget: redirect,
      stopMedia: br.stopMedia,
      abandonAudioFocus: br.abandonAudioFocus,
      disableNotifications: br.disableNotifications,
      notifyBuddy: br.notifyBuddy,
      intention: br.instead,
      params: {
        ...br.params,
        if (targetItems.isNotEmpty) ...targetMetaParams(targetItems),
      },
    );
  }

  BasicTargetItem _toBasicTarget(DslTargetAst t) => BasicTargetItem(
    id: t.key,
    label: t.label.isEmpty ? t.key : t.label,
    kind: t.kind,
    extensionId: t.extensionId,
    selectedSurfaces: t.surfaces,
    inAppBlocking: t.surfaces.isNotEmpty,
  );

  void _error(DslExprCall call, String message) {
    diagnostics.add(
      FlowDslDiagnostic(
        line: call.line,
        column: call.column,
        offset: call.offset,
        length: call.length,
        message: message,
      ),
    );
  }

  DslArgAst? _findArg(List<DslArgAst> args, String name, int pos) {
    for (final a in args) {
      if (a.name == name) return a;
    }
    if (pos < args.length && args[pos].name == null) return args[pos];
    return null;
  }

  String? _argString(List<DslArgAst> args, String name, int pos) {
    final v = _findArg(args, name, pos)?.value;
    return v is String ? v : null;
  }

  bool? _argBool(List<DslArgAst> args, String name) {
    for (final a in args) {
      if (a.name == name && a.value is bool) return a.value as bool;
    }
    return null;
  }

  int? _argInt(List<DslArgAst> args, String name, int pos) {
    final v = _findArg(args, name, pos)?.value;
    return v is int ? v : null;
  }

  int? _argMinutes(List<DslArgAst> args, String name, int pos) =>
      _valMinutes(_findArg(args, name, pos)?.value);

  int? _valMinutes(Object? v) {
    if (v is DslDurationVal) return (v.ms ~/ 60000).clamp(1, 1440);
    if (v is int) return v.clamp(1, 1440);
    return null;
  }

  int? _argSeconds(List<DslArgAst> args, String name) {
    for (final a in args) {
      if (a.name == name) {
        if (a.value is DslDurationVal) {
          return ((a.value as DslDurationVal).ms ~/ 1000).clamp(0, 3600);
        }
        if (a.value is int) return (a.value as int).clamp(0, 3600);
      }
    }
    return null;
  }

  List<String> _argStringList(List<DslArgAst> args, String name, int pos) {
    final v = _findArg(args, name, pos)?.value;
    if (v is List) return [for (final x in v) '$x'];
    if (v is String) return [v];
    return const [];
  }

  List<int> _parseDays(Object? val, DslExprCall call) {
    if (val is String) {
      final low = val.toLowerCase();
      if (low == 'daily' || low == 'all' || low == 'mon..sun') {
        return const [0, 1, 2, 3, 4, 5, 6];
      }
      if (low == 'weekdays' || low == 'mon..fri') return const [0, 1, 2, 3, 4];
      if (low == 'weekends' || low == 'sat..sun') return const [5, 6];
      if (low.contains('..')) {
        final parts = low.split('..');
        final s = _dayIndex(parts[0]);
        final e = _dayIndex(parts[1]);
        if (s != null && e != null) {
          final out = <int>[];
          var cur = s;
          while (true) {
            out.add(cur);
            if (cur == e) break;
            cur = (cur + 1) % 7;
          }
          return out..sort();
        }
      }
      final one = _dayIndex(low);
      if (one != null) return [one];
      _error(call, "Unknown weekday '$val'");
      return const [0, 1, 2, 3, 4, 5, 6];
    }
    if (val is List) {
      final out = <int>{};
      for (final item in val) {
        final idx = _dayIndex('$item'.toLowerCase());
        if (idx == null) {
          _error(call, "Unknown weekday '$item'");
        } else {
          out.add(idx);
        }
      }
      return out.isEmpty ? const [0, 1, 2, 3, 4, 5, 6] : (out.toList()..sort());
    }
    return const [0, 1, 2, 3, 4, 5, 6];
  }

  int? _dayIndex(String raw) => switch (raw) {
    'mon' || 'monday' => 0,
    'tue' || 'tuesday' => 1,
    'wed' || 'wednesday' => 2,
    'thu' || 'thursday' => 3,
    'fri' || 'friday' => 4,
    'sat' || 'saturday' => 5,
    'sun' || 'sunday' => 6,
    _ => null,
  };
}
