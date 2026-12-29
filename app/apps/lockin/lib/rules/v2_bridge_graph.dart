import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'save_flow.dart';
import 'surface_targets.dart';
import 'v2_bridge.dart';
import 'v2_bridge_gates.dart';
import 'v2_bridge_keywords.dart';

const _appsExtension = 'lockin.builtin.apps';
const _detectExtension = 'lockin.builtin.detect';
const _instagramExtension = 'lock-in.extension.social.instagram';
const _visionCutoffKeys = ['falconsLine', 'fiveClassLine'];

Map<String, Object?> _savedVisionCutoffs(Flow flow) => {
  'falconsLine': flow.hasFalconsLine() ? flow.falconsLine : null,
  'fiveClassLine': flow.hasFiveClassLine() ? flow.fiveClassLine : null,
};

List<FlowNode> _nodesWithVisionCutoffs(
  List<FlowNode> nodes,
  Map<String, Object?> cutoffs,
) => [
  for (final node in nodes)
    if (node.kind == FlowNodeKind.screenVision)
      node.copyWith(params: {...node.params, ...cutoffs})
    else
      node,
];

/// Rebuilds the Basic edits but keeps the cutoffs Basic mode does not expose.
RuleFlowGraph flowGraphForBasicEdit(
  BasicRuleModel model,
  RuleFlowGraph? previous,
) {
  final params = previous?.nodes
      .where((node) => node.kind == FlowNodeKind.screenVision)
      .firstOrNull
      ?.params;
  final graph = RuleFlowGraph.fromBasicModel(model);
  return graph.copyWith(
    nodes: _nodesWithVisionCutoffs(graph.nodes, {
      for (final key in _visionCutoffKeys) key: params?[key],
    }),
  );
}

/// Converts a stored [Flow] into an interactive [RuleFlowGraph] for Advanced Flow mode.
RuleFlowGraph flowGraphFromProto(
  Flow flow, {
  List<SocialAppPackOption> socialPacks = const [],
}) {
  if (!isAdvancedFlow(flow)) {
    final graph = RuleFlowGraph.fromBasicModel(
      basicModelFromFlow(flow, socialPacks: socialPacks),
    );
    return graph.copyWith(
      nodes: _nodesWithVisionCutoffs(graph.nodes, _savedVisionCutoffs(flow)),
    );
  }

  final scope = _extractDeviceScope(flow);
  final exceptions = [
    for (final ex in flow.exceptions)
      BasicTargetItem(
        id: hostTargetKey(ex),
        label: ex.label.isNotEmpty ? ex.label : hostTargetKey(ex),
        kind: ex.kind.isNotEmpty ? ex.kind : 'app',
        extensionId: ex.extensionId.isNotEmpty ? ex.extensionId : null,
      ),
  ];
  final domainAllowlist =
      flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
      flow.hasUniverse() &&
      flow.universe.domain ==
          UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS;
  final blockAtDns = flow.hasBlockAtDns() ? flow.blockAtDns : true;
  final missingPolicy = flow.hasMissingInput()
      ? switch (flow.missingInput.policy) {
          MissingPolicy.MISSING_POLICY_HOLD_AFFECTED => 'hold',
          MissingPolicy.MISSING_POLICY_SKIP_AND_REPORT => 'skip',
          MissingPolicy.MISSING_POLICY_LAST_TRUSTED => 'lastTrusted',
          _ => 'unspecified',
        }
      : 'unspecified';

  // Restore exact canvas topology when v2 flow_layout_json is present.
  final lists = keywordLists(flow);
  final savedLayout = decodeFlowLayout(flow.flowLayoutJson);
  final restored = savedLayout == null
      ? null
      : restoreKeywordNodes(savedLayout.nodes, lists);
  if (savedLayout != null && restored != null && restored.isNotEmpty) {
    return RuleFlowGraph(
      id: flow.id,
      title: flow.title.isEmpty ? 'Advanced Flow' : flow.title,
      enabled: flow.enabled,
      nodes: _nodesWithVisionCutoffs(restored, _savedVisionCutoffs(flow)),
      edges: savedLayout.edges,
      profileId: flow.profileId,
      deviceScopeMode: scope.mode,
      deviceScopeIds: scope.ids,
      exceptions: exceptions,
      domainAllowlistMode: domainAllowlist,
      blockAtDns: blockAtDns,
      missingInputPolicy: missingPolicy,
      missingInputMaxAgeMs: flow.hasMissingInput()
          ? flow.missingInput.maxAgeMs.toInt()
          : 0,
      explanationHeadline: flow.hasExplanation()
          ? flow.explanation.headline
          : '',
      explanationDetail: flow.hasExplanation() ? flow.explanation.detail : '',
      explanationNext: flow.hasExplanation() ? flow.explanation.next : '',
      notifyBuddy: flow.buddyVisible,
    );
  }

  final nodes = <FlowNode>[];
  final edges = <FlowEdge>[];
  var upstreamId = '';
  var nextSeq = 0;

  final everythingMode =
      flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
      flow.hasUniverse() &&
      flow.universe.domain == UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS;

  if (flow.selects.isNotEmpty || flow.screenWatch || everythingMode) {
    final targetItems = <BasicTargetItem>[];
    final socialSurfaces = <String, List<SelectorRef>>{};
    final visionCats = <String>{if (flow.screenWatch) 'adult'};
    for (final s in flow.selects) {
      if (s.kind == keywordSelectorKind) continue;
      if (s.kind == 'surface' && isSocialExtension(s.extensionId)) {
        (socialSurfaces[s.extensionId] ??= []).add(s);
      } else if (s.extensionId == _detectExtension && s.kind == 'category') {
        visionCats.add(s.key);
      } else {
        final key = hostTargetKey(s);
        targetItems.add(
          BasicTargetItem(
            id: key,
            label: s.label.isNotEmpty ? s.label : key,
            kind: s.kind.isNotEmpty ? s.kind : 'app',
            extensionId: s.extensionId.isNotEmpty ? s.extensionId : null,
          ),
        );
      }
    }
    absorbSocialSurfaces(targetItems, socialSurfaces, socialPacks);

    if (targetItems.isNotEmpty || everythingMode) {
      final labels = [for (final t in targetItems) t.label];
      final surfs = [for (final t in targetItems) ...t.selectedSurfaces];
      nodes.add(
        FlowNode(
          id: 'detect_apps',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.appOrSite,
          title: everythingMode ? 'Every App' : labels.join(', '),
          summary: everythingMode
              ? 'Any app opened'
              : (surfs.isEmpty ? 'Opened or active' : surfs.join(', ')),
          targets: labels,
          surfaces: surfs,
          params: {
            'everythingMode': everythingMode,
            ...targetMetaParams(targetItems),
          },
        ),
      );
      upstreamId = 'detect_apps';
    }

    for (final (index, list) in lists.indexed) {
      final id = index == 0 ? 'detect_keywords' : 'detect_keywords_$index';
      nodes.add(keywordNode(id, list));
      if (upstreamId.isNotEmpty) {
        edges.add(FlowEdge(fromId: upstreamId, toId: id));
      }
      upstreamId = id;
    }

    if (flow.screenWatch || visionCats.isNotEmpty) {
      final cats = visionCats.toList();
      nodes.add(
        FlowNode(
          id: 'detect_vision',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.screenVision,
          title: 'Adult Screen Check',
          summary: cats.join(', '),
          extensionId: 'lock-in.extension.vision.adult',
          extensionLabel: 'Vision',
          params: {
            'categories': cats,
            'sampleIntervalMs': flow.sampleIntervalMs,
            'settleMs': flow.settleMs > 0 ? flow.settleMs : 200,
            ..._savedVisionCutoffs(flow),
          },
        ),
      );
      if (upstreamId.isNotEmpty) {
        edges.add(FlowEdge(fromId: upstreamId, toId: 'detect_vision'));
      }
      upstreamId = 'detect_vision';
    }
  }

  if (flow.hasGate()) {
    final gateOut = hydrateGateTree(
      flow.gate,
      nodes: nodes,
      edges: edges,
      upstreamId: upstreamId,
      nextId: () => nextSeq++,
    );
    if (gateOut != null) upstreamId = gateOut;
  }

  if (flow.punishments.isNotEmpty) {
    for (var i = 0; i < flow.punishments.length; i++) {
      final b = flow.punishments[i];
      final nodeId = b.id.isNotEmpty ? b.id : 'punish_$i';
      final pNode = _punishNodeFromBranch(b, nodeId: nodeId, flow: flow);
      nodes.add(pNode);

      var branchUpstream = upstreamId;
      if (b.hasTriggerGate()) {
        final trigOut = hydrateGateTree(
          b.triggerGate,
          nodes: nodes,
          edges: edges,
          upstreamId: upstreamId,
          nextId: () => nextSeq++,
        );
        if (trigOut != null) branchUpstream = trigOut;
      }
      if (branchUpstream.isNotEmpty) {
        edges.add(FlowEdge(fromId: branchUpstream, toId: nodeId));
      }
      if (b.hasClearGate()) {
        final clearOut = hydrateGateTree(
          b.clearGate,
          nodes: nodes,
          edges: edges,
          upstreamId: '',
          nextId: () => nextSeq++,
        );
        if (clearOut != null) {
          edges.add(
            FlowEdge(fromId: clearOut, toId: nodeId, kind: FlowEdgeKind.clear),
          );
        }
      }
    }
  } else if (flow.hasRespond() && flow.respond.steps.isNotEmpty) {
    final fakeBranch = PunishmentBranch(
      id: 'punish_0',
      matchDetectedTargets: true,
      respond: flow.respond,
      intention: flow.hasIntention() ? flow.intention : null,
    );
    final pNode = _punishNodeFromBranch(
      fakeBranch,
      nodeId: 'punish_0',
      flow: flow,
    );
    nodes.add(pNode);
    if (upstreamId.isNotEmpty) {
      edges.add(FlowEdge(fromId: upstreamId, toId: pNode.id));
    }
  }

  return RuleFlowGraph(
    id: flow.id,
    title: flow.title.isEmpty ? 'Advanced Flow' : flow.title,
    enabled: flow.enabled,
    nodes: nodes,
    edges: edges,
    profileId: flow.profileId,
    deviceScopeMode: scope.mode,
    deviceScopeIds: scope.ids,
    exceptions: exceptions,
    domainAllowlistMode: domainAllowlist,
    blockAtDns: blockAtDns,
    missingInputPolicy: missingPolicy,
    missingInputMaxAgeMs: flow.hasMissingInput()
        ? flow.missingInput.maxAgeMs.toInt()
        : 0,
    explanationHeadline: flow.hasExplanation() ? flow.explanation.headline : '',
    explanationDetail: flow.hasExplanation() ? flow.explanation.detail : '',
    explanationNext: flow.hasExplanation() ? flow.explanation.next : '',
    notifyBuddy: flow.buddyVisible,
  );
}

/// Compiles a [RuleFlowGraph] back into a saveable [Flow] with full DAG boolean
/// gates, per-branch trigger & clear gates, escalation ladders, and layout JSON.
Flow flowFromGraph(
  RuleFlowGraph graph, {
  Flow? base,
  List<SocialAppPackOption> socialPacks = const [],
}) {
  final flow = base != null ? base.deepCopy() : Flow();
  final baseSelects = base?.selects.toList() ?? const <SelectorRef>[];

  flow.id = graph.id.isNotEmpty
      ? graph.id
      : 'flow-${DateTime.now().millisecondsSinceEpoch}';
  flow.title = graph.title.trim().isEmpty
      ? 'Untitled Flow'
      : graph.title.trim();
  flow.summary = graph.plainEnglishSummary();
  flow.enabled = graph.enabled;
  flow.profileId = graph.profileId;
  flow.selectMode = SelectMode.SELECT_MODE_LISTED;
  flow.clearUniverse();
  flow.selects.clear();
  flow.exceptions.clear();
  flow.punishments.clear();
  flow.clearDrivingConfig();
  flow.clearDownloadConfig();
  flow.screenWatch = false;
  flow.blockAtDns = graph.blockAtDns;

  // Device scope
  if (graph.deviceScopeMode == 'platforms' && graph.deviceScopeIds.isNotEmpty) {
    flow.deviceScope = DeviceScope(
      platforms: PlatformList(
        platforms: [
          for (final p in graph.deviceScopeIds)
            p == 'linux' ? Platform.PLATFORM_LINUX : Platform.PLATFORM_ANDROID,
        ],
      ),
    );
  } else if (graph.deviceScopeMode == 'devices' &&
      graph.deviceScopeIds.isNotEmpty) {
    flow.deviceScope = DeviceScope(
      only: DeviceList(deviceIds: graph.deviceScopeIds),
    );
  } else {
    flow.clearDeviceScope();
  }

  // Exceptions
  for (final ex in graph.exceptions) {
    flow.exceptions.add(selectorForBasicTarget(ex, baseSelects: baseSelects));
  }

  // Missing input policy
  switch (graph.missingInputPolicy) {
    case 'hold':
      flow.missingInput = MissingInput(
        policy: MissingPolicy.MISSING_POLICY_HOLD_AFFECTED,
        maxAgeMs: Int64(graph.missingInputMaxAgeMs),
      );
    case 'skip':
      flow.missingInput = MissingInput(
        policy: MissingPolicy.MISSING_POLICY_SKIP_AND_REPORT,
        maxAgeMs: Int64(graph.missingInputMaxAgeMs),
      );
    case 'lastTrusted':
      flow.missingInput = MissingInput(
        policy: MissingPolicy.MISSING_POLICY_LAST_TRUSTED,
        maxAgeMs: Int64(graph.missingInputMaxAgeMs),
      );
    default:
      flow.clearMissingInput();
  }

  // Explanation overrides
  if (graph.explanationHeadline.trim().isNotEmpty ||
      graph.explanationDetail.trim().isNotEmpty ||
      graph.explanationNext.trim().isNotEmpty) {
    flow.explanation = Explanation(
      headline: graph.explanationHeadline.trim(),
      detail: graph.explanationDetail.trim(),
      next: graph.explanationNext.trim(),
    );
  } else {
    cleanLegacyExplanation(flow, base);
  }

  if (graph.domainAllowlistMode) {
    flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
    flow.universe = TargetUniverse(
      domain: UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS,
    );
  }

  final activeNodes = graph.nodes.where((n) => !n.disabled).toList();
  final detectNodes = activeNodes
      .where((n) => n.category == FlowNodeCategory.detect)
      .toList();
  final multiDetect = detectNodes.length > 1;

  // Collect selectors and detect-level parameters from all enabled Detect nodes.
  for (final node in activeNodes) {
    switch (node.kind) {
      case FlowNodeKind.appOrSite:
      case FlowNodeKind.usageQuota:
        if (node.params['everythingMode'] == true &&
            !graph.domainAllowlistMode) {
          flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
          flow.universe = TargetUniverse(
            domain: UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS,
          );
        }
        final items = targetMetaFromParams(
          node.params,
          fallbackLabels: node.targets,
        );
        for (final target in items) {
          final surfaceExt = surfaceExtensionFor(target, socialPacks);
          if (target.inAppBlocking &&
              target.selectedSurfaces.isNotEmpty &&
              surfaceExt != null) {
            for (final surf in target.selectedSurfaces) {
              flow.selects.add(
                surfaceSelector(
                  extensionId: surfaceExt,
                  raw: surf,
                  packs: socialPacks,
                ),
              );
            }
          } else {
            flow.selects.add(
              selectorForBasicTarget(target, baseSelects: baseSelects),
            );
          }
        }
        // Carry legacy top-level surfaces only when no targetMeta carried them.
        if (items.every((t) => t.selectedSurfaces.isEmpty)) {
          for (final s in node.surfaces) {
            final extId =
                node.extensionId != null && isSocialExtension(node.extensionId!)
                ? node.extensionId!
                : _instagramExtension;
            flow.selects.add(
              surfaceSelector(extensionId: extId, raw: s, packs: socialPacks),
            );
          }
        }
      case FlowNodeKind.screenVision:
        flow.screenWatch = true;
        final cats =
            (node.params['categories'] as List?)?.cast<String>() ?? ['adult'];
        for (final c in cats) {
          if (c == 'adult') continue;
          flow.selects.add(
            SelectorRef(
              extensionId: _detectExtension,
              kind: 'category',
              key: c,
              label: c,
            ),
          );
        }
        final sample = (node.params['sampleIntervalMs'] as int?) ?? 0;
        if (sample > 0) flow.sampleIntervalMs = sample;
        final settle = (node.params['settleMs'] as int?) ?? 0;
        if (settle > 0) flow.settleMs = settle;
      case FlowNodeKind.keywords:
        final words =
            (node.params['keywords'] as List?)?.cast<String>() ?? const [];
        if (words.isNotEmpty) {
          flow.selects.add(
            editorKeywordSelector(
              words: words,
              smartFilter: node.smartFilter,
              scanScope: node.params['scanScope'],
              scanPackages:
                  (node.params['scanPackages'] as List?)?.cast<String>() ??
                  const [],
              exemptPackages:
                  (node.params['exemptPackages'] as List?)?.cast<String>() ??
                  const [],
            ),
          );
        }
      case FlowNodeKind.drivingSpeed:
        flow.drivingConfig = drivingConfigFromNode(node);
      case FlowNodeKind.downloadProtection:
        flow.downloadConfig = downloadConfigFromNode(node);
      default:
        break;
    }
  }

  // Compile punishments & their upstream trigger/clear gates via real DAG walk.
  final punishNodes = activeNodes
      .where((n) => n.category == FlowNodeCategory.punish)
      .toList();
  var anyNotifyBuddy = graph.notifyBuddy;
  final branchGates = <String, Gate?>{};

  for (final pNode in punishNodes) {
    if (pNode.notifyBuddy) anyNotifyBuddy = true;
    final repeatNode = findRepeatHitsForPunish(graph, pNode.id);
    final branch = _branchFromPunishNode(
      pNode,
      repeatNode: repeatNode,
      baseSelects: baseSelects,
    );

    // Clear gate: combine Clear edges wired into pNode + inline clearGate param.
    final clearGates = <Gate>[];
    final wiredClear = compileUpstreamGateForNode(
      graph,
      pNode.id,
      edgeKind: FlowEdgeKind.clear,
      forceQuotaCounted: multiDetect,
      selectorOf: (t) => selectorForBasicTarget(t, baseSelects: baseSelects),
    );
    if (wiredClear != null) clearGates.add(wiredClear);
    if (pNode.params['clearGate'] is Map) {
      final inlineClear = signalGateFromParams(
        pNode.params['clearGate'] as Map,
      );
      if (inlineClear != null) clearGates.add(inlineClear);
    }
    if (clearGates.isNotEmpty) {
      final combinedClear = clearGates.length == 1
          ? clearGates.single
          : Gate(any: GateList(gates: clearGates));
      branch.clearGate = combinedClear;
      // Also wire AlarmAction.stop so alarm plans honor the clear gate.
      for (final step in branch.respond.steps) {
        if (step.hasAlarm()) {
          step.alarm.stop = combinedClear.deepCopy();
        }
      }
    }

    final upstreamGate = compileUpstreamGateForNode(
      graph,
      pNode.id,
      edgeKind: FlowEdgeKind.trigger,
      forceQuotaCounted: multiDetect,
      selectorOf: (t) => selectorForBasicTarget(t, baseSelects: baseSelects),
    );
    branchGates[pNode.id] = upstreamGate;
    flow.punishments.add(branch);
  }

  // Determine Flow.gate vs per-branch PunishmentBranch.trigger_gate.
  if (punishNodes.length == 1) {
    final g = branchGates[punishNodes.single.id];
    if (g != null) {
      flow.gate = g;
    } else {
      flow.clearGate();
    }
  } else if (punishNodes.length > 1) {
    // Check if every branch has the exact same upstream gate.
    final allGates = [for (final p in punishNodes) branchGates[p.id]];
    final first = allGates.first;
    final allSame =
        first != null &&
        allGates.every(
          (g) => g != null && g.writeToJson() == first.writeToJson(),
        );
    if (allSame) {
      flow.gate = first;
    } else {
      flow.clearGate();
      for (var i = 0; i < punishNodes.length; i++) {
        final g = branchGates[punishNodes[i].id];
        if (g != null) {
          flow.punishments[i].triggerGate = g;
        }
      }
    }
  } else {
    // No punish nodes yet: compile any condition/logic roots directly to Flow.gate.
    final looseGates = <Gate>[];
    for (final n in activeNodes) {
      final g = gateFromConditionNode(
        n,
        forceQuotaCounted: multiDetect,
        selectorOf: (t) => selectorForBasicTarget(t, baseSelects: baseSelects),
      );
      if (g != null) looseGates.add(g);
    }
    if (looseGates.isEmpty) {
      flow.clearGate();
    } else if (looseGates.length == 1) {
      flow.gate = looseGates.single;
    } else {
      flow.gate = Gate(all: GateList(gates: looseGates));
    }
  }

  flow.buddyVisible = anyNotifyBuddy;

  if (flow.punishments.isNotEmpty) {
    flow.respond = flow.punishments.first.respond.deepCopy();
    if (flow.punishments.first.hasIntention()) {
      flow.intention = flow.punishments.first.intention.deepCopy();
    }
  }
  if (flow.screenWatch || base?.screenWatch == true) {
    // The pair is flow-wide. The editor keeps the vision nodes in sync.
    final params = activeNodes.where(
      (node) => node.kind == FlowNodeKind.screenVision,
    );
    final primary = params
        .where((node) => node.params.containsKey('falconsLine'))
        .firstOrNull;
    final confirmer = params
        .where((node) => node.params.containsKey('fiveClassLine'))
        .firstOrNull;
    final falcons = (primary?.params['falconsLine'] as num?)?.toDouble();
    final five = (confirmer?.params['fiveClassLine'] as num?)?.toDouble();
    if (falcons == null) {
      flow.clearFalconsLine();
    } else {
      flow.falconsLine = falcons;
    }
    if (five == null) {
      flow.clearFiveClassLine();
    } else {
      flow.fiveClassLine = five;
    }
  }
  // Layout can save while a protection challenge is pending. Do not copy
  // proposed enforcement values into that independently persisted field.
  flow.flowLayoutJson = encodeFlowLayout(
    graph.copyWith(
      nodes: [
        for (final node in graph.nodes)
          if (node.kind == FlowNodeKind.screenVision)
            node.copyWith(
              params: Map.of(node.params)
                ..removeWhere((key, _) => _visionCutoffKeys.contains(key)),
            )
          else if (node.kind == FlowNodeKind.keywords)
            node.copyWith(
              params: Map.of(node.params)
                ..remove(keywordParamBrowserEnforcement),
            )
          else
            node,
      ],
    ),
  );
  return flow;
}

PunishmentBranch _branchFromPunishNode(
  FlowNode node, {
  FlowNode? repeatNode,
  required List<SelectorRef> baseSelects,
}) {
  final targetItems = targetMetaFromParams(
    node.params,
    fallbackLabels: node.targets,
  );
  final primaryStep = _stepFromPunishNode(
    node,
    fromAttempt: ((repeatNode?.params['fromAttempt'] as int?) ?? 1).clamp(
      1,
      100,
    ),
  );
  final steps = <ResponseStep>[primaryStep];

  // Append any multi-step escalation steps configured on the node.
  final rawEsc = node.params['escalationSteps'];
  if (rawEsc is List) {
    for (final item in rawEsc) {
      if (item is! Map) continue;
      final att = ((item['fromAttempt'] as int?) ?? 2).clamp(1, 100);
      final act = (item['action'] as String?) ?? 'block';
      final lockMin = (item['lockoutMinutes'] as int?) ?? 0;
      steps.add(_escalationStep(att, act, lockMin, node.notifyBuddy));
    }
  }

  final ladder = ResponseLadder(steps: steps);
  if (repeatNode != null) {
    final rst = (repeatNode.params['reset'] as String?) ?? 'day';
    ladder.reset = switch (rst) {
      'rolling' => LadderReset.LADDER_RESET_ROLLING,
      'never' => LadderReset.LADDER_RESET_NEVER,
      _ => LadderReset.LADDER_RESET_DAY,
    };
    if (ladder.reset == LadderReset.LADDER_RESET_ROLLING) {
      ladder.resetMinutes = ((repeatNode.params['resetMinutes'] as int?) ?? 60)
          .clamp(5, 1440);
    }
    ladder.countScope = repeatNode.params['countScope'] == 'perTarget'
        ? AttemptScope.ATTEMPT_SCOPE_PER_TARGET
        : AttemptScope.ATTEMPT_SCOPE_PER_FLOW;
  }

  final branch = PunishmentBranch(
    id: node.id,
    title: node.title,
    matchDetectedTargets: node.matchDetectedTargets,
    targets: [
      for (final t in targetItems)
        selectorForBasicTarget(t, baseSelects: baseSelects),
    ],
    respond: ladder,
    intention: node.intention.trim().isNotEmpty
        ? Intention(instead: node.intention.trim())
        : null,
  );
  switch (node.duration.kind) {
    case PunishmentDurationKind.minutes:
      branch.activeMinutes = node.duration.value;
    case PunishmentDurationKind.restOfDay:
      branch.activeRestOfDay = true;
    case PunishmentDurationKind.days:
      branch.activeDays = node.duration.value;
    case PunishmentDurationKind.whileTriggered:
    case PunishmentDurationKind.untilCleared:
      break;
  }
  return branch;
}

ResponseStep _escalationStep(
  int fromAttempt,
  String action,
  int lockoutMinutes,
  bool notifyBuddy,
) {
  final step = ResponseStep(fromAttempt: fromAttempt, notifyBuddy: notifyBuddy);
  switch (action) {
    case 'warn':
      step.warn = WarnAction();
    case 'reflect':
      step.reflect = ReflectAction(seconds: 15);
    case 'whyPrompt':
      step.whyPrompt = WhyPromptAction(minChars: 15);
    case 'close':
      step.block = BlockAction(dismiss: true, lockoutMinutes: lockoutMinutes);
    case 'suspend':
      step.block = BlockAction(
        suspendPackage: true,
        lockoutMinutes: lockoutMinutes,
      );
    default:
      step.block = BlockAction(lockoutMinutes: lockoutMinutes);
  }
  return step;
}

ResponseStep _stepFromPunishNode(FlowNode node, {int fromAttempt = 1}) {
  final step = ResponseStep(
    fromAttempt: fromAttempt,
    notifyBuddy: node.notifyBuddy,
  );
  switch (node.kind) {
    case FlowNodeKind.ringAlarm:
      step.alarm = AlarmAction(
        soundId: node.alarmConfig?.toneId ?? 'morning_bell',
        volumePercent: node.alarmConfig?.volumePercent ?? 100,
        intervalMs: Int64(
          (node.alarmConfig?.repeatIntervalMinutes ?? 5) * 60000,
        ),
      );
    case FlowNodeKind.redirect:
      final dest = node.redirectTarget;
      step.redirect = RedirectAction(
        target: dest != null
            ? SelectorRef(
                extensionId: dest.extensionId,
                kind: dest.kind,
                key: dest.id,
                label: dest.label,
              )
            : SelectorRef(
                extensionId: _instagramExtension,
                kind: 'surface',
                key: 'dms',
                label: 'Direct Messages',
              ),
      );
    case FlowNodeKind.mindfulPause:
      step.reflect = ReflectAction(
        seconds: (node.params['pauseSeconds'] as int?) ?? 15,
      );
    case FlowNodeKind.hideSurface:
      step.hideSurface = HideSurfaceAction();
    case FlowNodeKind.whyPrompt:
      step.whyPrompt = WhyPromptAction(
        minChars: ((node.params['minChars'] as int?) ?? 15).clamp(1, 300),
      );
    case FlowNodeKind.timedDelay:
      step.delay = DelayAction(
        seconds: ((node.params['delaySeconds'] as int?) ?? 15).clamp(3, 300),
        leave: node.params['leavePolicy'] == 'keep'
            ? LeavePolicy.LEAVE_POLICY_KEEP
            : LeavePolicy.LEAVE_POLICY_RESTART,
      );
    case FlowNodeKind.displayFilter:
      step.displayFilter = DisplayFilterAction(
        grayscale: (node.params['grayscale'] as bool?) ?? true,
        muteNotifications: (node.params['muteNotifications'] as bool?) ?? false,
        dimPercent: ((node.params['dimPercent'] as int?) ?? 0).clamp(0, 90),
      );
    case FlowNodeKind.periodicPing:
      step.ping = PingAction(
        intervalMinutes: ((node.params['pingIntervalMinutes'] as int?) ?? 5)
            .clamp(1, 180),
        vibrate: (node.params['pingVibrate'] as bool?) ?? true,
        sound: (node.params['pingSound'] as bool?) ?? false,
      );
    case FlowNodeKind.notifyBuddy:
      step.warn = WarnAction();
      step.notifyBuddy = true;
    case FlowNodeKind.stopMedia:
      final mediaBlock = BlockAction(
        stopMedia: true,
        abandonAudioFocus: node.abandonAudioFocus,
      );
      if (node.duration.kind == PunishmentDurationKind.restOfDay) {
        mediaBlock.lockoutRestOfDay = true;
      } else if (node.duration.kind == PunishmentDurationKind.minutes) {
        mediaBlock.lockoutMinutes = node.duration.value;
      }
      step.block = mediaBlock;
    case FlowNodeKind.closeApp:
    case FlowNodeKind.suspendApp:
    case FlowNodeKind.blockScreen:
    default:
      final block = BlockAction(
        dismiss: node.kind == FlowNodeKind.closeApp,
        suspendPackage: node.kind == FlowNodeKind.suspendApp,
        stopMedia: node.stopMedia,
        abandonAudioFocus: node.abandonAudioFocus,
        disableNotifications: node.disableNotifications,
      );
      if (node.duration.kind == PunishmentDurationKind.restOfDay) {
        block.lockoutRestOfDay = true;
      } else if (node.duration.kind == PunishmentDurationKind.minutes) {
        block.lockoutMinutes = node.duration.value;
      }
      step.block = block;
  }
  return step;
}

FlowNode _punishNodeFromBranch(
  PunishmentBranch b, {
  required String nodeId,
  required Flow flow,
}) {
  final step = b.hasRespond() && b.respond.steps.isNotEmpty
      ? b.respond.steps.first
      : null;
  final kind = flowKindFromStep(step, flow: flow);
  final duration = b.activeRestOfDay
      ? const PunishmentDuration.restOfDay()
      : (b.activeDays > 0
            ? PunishmentDuration.days(b.activeDays)
            : (b.activeMinutes > 0
                  ? PunishmentDuration.minutes(b.activeMinutes)
                  : (b.hasClearGate()
                        ? const PunishmentDuration.untilCleared()
                        : const PunishmentDuration.whileTriggered())));
  final targets = [
    for (final t in b.targets)
      BasicTargetItem(
        id: hostTargetKey(t),
        label: t.label.isNotEmpty ? t.label : hostTargetKey(t),
        kind: t.kind.isNotEmpty ? t.kind : 'app',
        extensionId: t.extensionId.isNotEmpty ? t.extensionId : null,
      ),
  ];
  final targetLabels = [for (final t in targets) t.label];
  RedirectTarget? redirectTarget;
  if (step?.hasRedirect() == true && step!.redirect.hasTarget()) {
    final t = step.redirect.target;
    redirectTarget = RedirectTarget(
      id: t.key,
      label: t.label.isNotEmpty ? t.label : t.key,
      kind: t.kind.isNotEmpty ? t.kind : 'app',
      extensionId: t.extensionId.isNotEmpty ? t.extensionId : _appsExtension,
    );
  }
  final params = <String, Object?>{
    ...targetMetaParams(targets),
    if (step?.hasReflect() == true) 'pauseSeconds': step!.reflect.seconds,
    if (step?.hasWhyPrompt() == true) 'minChars': step!.whyPrompt.minChars,
    if (step?.hasDelay() == true) ...{
      'delaySeconds': step!.delay.seconds,
      'leavePolicy': step.delay.leave == LeavePolicy.LEAVE_POLICY_KEEP
          ? 'keep'
          : 'restart',
    },
    if (step?.hasDisplayFilter() == true) ...{
      'grayscale': step!.displayFilter.grayscale,
      'muteNotifications': step.displayFilter.muteNotifications,
      'dimPercent': step.displayFilter.dimPercent,
    },
    if (step?.hasPing() == true) ...{
      'pingIntervalMinutes': step!.ping.intervalMinutes,
      'pingVibrate': step.ping.vibrate,
      'pingSound': step.ping.sound,
    },
  };
  if (b.hasRespond() && b.respond.steps.length > 1) {
    params['escalationSteps'] = [
      for (final extra in b.respond.steps.skip(1))
        {
          'fromAttempt': extra.fromAttempt,
          'action': _escalationActionName(extra),
          'lockoutMinutes': extra.hasBlock() ? extra.block.lockoutMinutes : 0,
        },
    ];
  }
  return FlowNode(
    id: nodeId,
    category: FlowNodeCategory.punish,
    kind: kind,
    title: b.title.isNotEmpty ? b.title : 'Punish Apps',
    summary: switch (kind) {
      FlowNodeKind.ringAlarm => 'Protected audio · ${duration.shortLabel}',
      FlowNodeKind.redirect =>
        'To ${redirectTarget?.label ?? 'Pick app'} · ${duration.shortLabel}',
      _ =>
        '${b.matchDetectedTargets ? 'Detected items' : targetLabels.join(', ')} · ${duration.shortLabel}',
    },
    matchDetectedTargets: b.matchDetectedTargets,
    targets: targetLabels,
    duration: duration,
    redirectTarget: redirectTarget,
    stopMedia:
        (step?.hasBlock() == true &&
            (step!.block.stopMedia || step.block.abandonAudioFocus)) ||
        (step?.hasStopMedia() == true),
    abandonAudioFocus:
        (step?.hasBlock() == true && step!.block.abandonAudioFocus) ||
        (step?.hasStopMedia() == true && step!.stopMedia.abandonFocus),
    disableNotifications:
        step?.hasBlock() == true && step!.block.disableNotifications,
    notifyBuddy: step?.notifyBuddy ?? flow.buddyVisible,
    alarmConfig: step?.hasAlarm() == true
        ? AlarmAudioConfig(
            toneId: step!.alarm.soundId.isEmpty
                ? 'morning_bell'
                : step.alarm.soundId,
            toneLabel: step.alarm.soundId.isEmpty
                ? 'Morning Bell (Default)'
                : step.alarm.soundId,
            isProtected: true,
            volumePercent: step.alarm.volumePercent > 0
                ? step.alarm.volumePercent
                : 100,
            repeatIntervalMinutes: step.alarm.intervalMs > 0
                ? (step.alarm.intervalMs.toInt() ~/ 60000).clamp(1, 60)
                : 5,
          )
        : null,
    intention: b.hasIntention() ? b.intention.instead : '',
    params: params,
  );
}

String _escalationActionName(ResponseStep step) {
  if (step.hasWarn()) return 'warn';
  if (step.hasReflect()) return 'reflect';
  if (step.hasWhyPrompt()) return 'whyPrompt';
  if (step.hasBlock()) {
    if (step.block.suspendPackage) return 'suspend';
    if (step.block.dismiss) return 'close';
  }
  return 'block';
}

({String mode, List<String> ids}) _extractDeviceScope(Flow flow) {
  if (!flow.hasDeviceScope()) return (mode: 'all', ids: const []);
  final ds = flow.deviceScope;
  if (ds.hasPlatforms() && ds.platforms.platforms.isNotEmpty) {
    return (
      mode: 'platforms',
      ids: [
        for (final p in ds.platforms.platforms)
          p == Platform.PLATFORM_LINUX ? 'linux' : 'android',
      ],
    );
  }
  if (ds.hasOnly() && ds.only.deviceIds.isNotEmpty) {
    return (mode: 'devices', ids: ds.only.deviceIds.toList());
  }
  return (mode: 'all', ids: const []);
}
