import 'basic_rule_model.dart';
import 'rule_flow_node.dart';

/// Whether a wire carries a normal trigger/condition input or a punishment clear condition.
enum FlowEdgeKind { trigger, clear }

/// Directed connection between two [FlowNode]s in a [RuleFlowGraph].
class FlowEdge {
  const FlowEdge({
    required this.fromId,
    required this.toId,
    this.kind = FlowEdgeKind.trigger,
  });

  final String fromId;
  final String toId;
  final FlowEdgeKind kind;

  @override
  bool operator ==(Object other) =>
      other is FlowEdge &&
      other.fromId == fromId &&
      other.toId == toId &&
      other.kind == kind;

  @override
  int get hashCode => Object.hash(fromId, toId, kind);
}

/// Top-to-bottom directed acyclic flow graph powering `AdvancedFlowEditorScreen`.
class RuleFlowGraph {
  const RuleFlowGraph({
    this.id = '',
    this.title = 'Untitled Flow',
    this.enabled = true,
    this.nodes = const [],
    this.edges = const [],
    this.profileId = '',
    this.deviceScopeMode = 'all',
    this.deviceScopeIds = const [],
    this.exceptions = const [],
    this.domainAllowlistMode = false,
    this.blockAtDns = true,
    this.missingInputPolicy = 'unspecified',
    this.missingInputMaxAgeMs = 0,
    this.explanationHeadline = '',
    this.explanationDetail = '',
    this.explanationNext = '',
    this.notifyBuddy = false,
  });

  final String id;
  final String title;
  final bool enabled;
  final List<FlowNode> nodes;
  final List<FlowEdge> edges;
  final String profileId;

  /// `'all'`, `'platforms'`, or `'devices'`.
  final String deviceScopeMode;

  /// Platform names (`'android'`, `'linux'`) or device IDs when scoped.
  final List<String> deviceScopeIds;

  /// Never-matched target exceptions (app, host, list, etc.).
  final List<BasicTargetItem> exceptions;
  final bool domainAllowlistMode;
  final bool blockAtDns;

  /// `'unspecified'`, `'hold'`, `'skip'`, or `'lastTrusted'`.
  final String missingInputPolicy;
  final int missingInputMaxAgeMs;
  final String explanationHeadline;
  final String explanationDetail;
  final String explanationNext;
  final bool notifyBuddy;

  FlowNode? nodeById(String id) {
    for (final node in nodes) {
      if (node.id == id) return node;
    }
    return null;
  }

  /// True if [nodeId] has at least one incoming [FlowEdgeKind.trigger] wire.
  bool hasIncomingTriggerEdge(String nodeId) =>
      edges.any((e) => e.toId == nodeId && e.kind == FlowEdgeKind.trigger);

  /// True when the graph can be represented cleanly in Basic Mode without data loss.
  bool canConvertToBasic() {
    if (deviceScopeMode != 'all' ||
        exceptions.isNotEmpty ||
        domainAllowlistMode ||
        !blockAtDns ||
        missingInputPolicy != 'unspecified' ||
        explanationHeadline.isNotEmpty ||
        explanationDetail.isNotEmpty ||
        explanationNext.isNotEmpty) {
      return false;
    }
    final activeNodes = nodes.where((n) => !n.disabled).toList();
    final activeIds = activeNodes.map((n) => n.id).toSet();
    if (edges.any(
      (e) =>
          e.kind == FlowEdgeKind.clear &&
          activeIds.contains(e.fromId) &&
          activeIds.contains(e.toId),
    )) {
      return false;
    }
    final detects = activeNodes
        .where((n) => n.category == FlowNodeCategory.detect)
        .toList();
    final logics = activeNodes
        .where((n) => n.category == FlowNodeCategory.logic)
        .toList();
    final punishes = activeNodes
        .where((n) => n.category == FlowNodeCategory.punish)
        .toList();
    if (logics.isNotEmpty) return false;
    if (punishes.length != 1) return false;
    final schedules = activeNodes
        .where((n) => n.kind == FlowNodeKind.schedule)
        .toList();
    final cooldowns = activeNodes
        .where((n) => n.kind == FlowNodeKind.cooldown)
        .toList();
    if (schedules.length > 1 || cooldowns.length > 1) return false;
    for (final s in schedules) {
      final wins = s.params['windows'] as List?;
      if (wins != null && wins.length > 1) return false;
    }
    final hasQuota = detects.any((d) => d.kind == FlowNodeKind.usageQuota);
    final whenCount =
        (hasQuota ? 1 : 0) +
        (schedules.isNotEmpty ? 1 : 0) +
        (cooldowns.isNotEmpty ? 1 : 0);
    if (whenCount > 1) return false;
    for (final n in activeNodes) {
      if (n.kind == FlowNodeKind.repeatHits ||
          n.kind == FlowNodeKind.profile ||
          n.kind == FlowNodeKind.extensionSignal) {
        return false;
      }
    }
    final punish = punishes.single;
    if (!_allNodesTrigger(punish.id, activeNodes)) return false;
    if (notifyBuddy && !punish.notifyBuddy) return false;
    if (punish.duration.kind == PunishmentDurationKind.days ||
        punish.duration.kind == PunishmentDurationKind.untilCleared) {
      return false;
    }
    if (punish.params['clearGate'] != null ||
        ((punish.params['escalationSteps'] as List?)?.isNotEmpty ?? false)) {
      return false;
    }
    const basicPunishKinds = {
      FlowNodeKind.blockScreen,
      FlowNodeKind.closeApp,
      FlowNodeKind.redirect,
      FlowNodeKind.ringAlarm,
      FlowNodeKind.mindfulPause,
      FlowNodeKind.suspendApp,
      FlowNodeKind.notifyBuddy,
    };
    if (!basicPunishKinds.contains(punish.kind)) return false;
    const basicDetectKinds = {
      FlowNodeKind.appOrSite,
      FlowNodeKind.usageQuota,
      FlowNodeKind.screenVision,
      FlowNodeKind.keywords,
    };
    if (detects.any((node) => !basicDetectKinds.contains(node.kind))) {
      return false;
    }
    final primary = [
      for (final node in detects)
        if (node.kind == FlowNodeKind.appOrSite ||
            node.kind == FlowNodeKind.usageQuota)
          node,
    ];
    if (primary.length > 1 ||
        detects.where((node) => node.kind == FlowNodeKind.screenVision).length >
            1 ||
        detects.where((node) => node.kind == FlowNodeKind.keywords).length >
            1) {
      return false;
    }
    // A Basic rule with no apps yet is only a condition and a punishment.
    // Screen Check and Keywords are extra detect blocks Basic still owns.
    if (primary.isEmpty) {
      final named = _targetsFromNode(punish);
      return !punish.matchDetectedTargets || named.isEmpty;
    }
    return _punishFollowsDetection(primary.single, punish);
  }

  // Basic ANDs all of its conditions. A disconnected Advanced condition must
  // not suddenly become active just because the user switched modes.
  // Disabled nodes stay on the canvas and are skipped here.
  bool _allNodesTrigger(String punishmentId, List<FlowNode> activeNodes) {
    final inputs = <String, List<String>>{};
    final ids = activeNodes.map((node) => node.id).toSet();
    if (ids.length != activeNodes.length) return false;
    final allIds = nodes.map((node) => node.id).toSet();
    for (final edge in edges) {
      if (!allIds.contains(edge.fromId) || !allIds.contains(edge.toId)) {
        return false;
      }
      if (!ids.contains(edge.fromId) || !ids.contains(edge.toId)) continue;
      if (edge.fromId == punishmentId) return false;
      inputs.putIfAbsent(edge.toId, () => []).add(edge.fromId);
    }
    final visiting = <String>{};
    final reached = <String>{};
    bool visit(String id) {
      if (reached.contains(id)) return true;
      if (!visiting.add(id)) return false;
      for (final source in inputs[id] ?? const <String>[]) {
        if (!visit(source)) return false;
      }
      visiting.remove(id);
      reached.add(id);
      return true;
    }

    return visit(punishmentId) && reached.length == activeNodes.length;
  }

  /// Concise 1-line summary for Rules Home cards (`Detect → Punish`).
  String plainEnglishSummary() {
    final detects = nodes
        .where((n) => !n.disabled && n.category == FlowNodeCategory.detect)
        .map((n) => n.title)
        .toList();
    final punishes = nodes
        .where((n) => !n.disabled && n.category == FlowNodeCategory.punish)
        .map((n) => '${n.title} (${n.duration.shortLabel})')
        .toList();
    if (detects.isEmpty && punishes.isEmpty) return 'Empty flow';
    if (detects.isEmpty) return punishes.join(' + ');
    if (punishes.isEmpty) return detects.join(' + ');
    return '${detects.join(' or ')} → ${punishes.join(' + ')}';
  }

  /// Lossless upgrade from a [BasicRuleModel] into a top-to-bottom [RuleFlowGraph].
  factory RuleFlowGraph.fromBasicModel(BasicRuleModel basic) {
    final builtNodes = <FlowNode>[];
    final builtEdges = <FlowEdge>[];
    var prevId = '';

    final targetLabels = basic.targets.map((t) => t.label).toList();
    final uniqueTargetLabels = _dedupeLabels(targetLabels);
    final targetIds = basic.targets.map((t) => t.id).toList();
    final surfaces = [for (final t in basic.targets) ...t.selectedSurfaces];

    if (basic.whenKind == BasicWhenKind.limit ||
        basic.whenKind == BasicWhenKind.goal) {
      final goal = basic.whenKind == BasicWhenKind.goal;
      builtNodes.add(
        FlowNode(
          id: 'detect_1',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.usageQuota,
          title: uniqueTargetLabels.isEmpty
              ? (goal ? 'Goal' : 'App Quota')
              : uniqueTargetLabels.join(', '),
          summary: basic.quotaNodeSummary,
          targets: targetLabels,
          surfaces: surfaces,
          params: {
            'limitMinutes': basic.limitMinutes,
            'metric': goal ? 'minutes' : basic.quotaMetric,
            'window': basic.quotaWindow,
            'rollingMinutes': basic.rollingMinutes,
            'direction': goal ? 'goal' : 'limit',
            'perApp': basic.perApp,
            'countMedia': basic.countMedia,
            'targetIds': targetIds,
            'everythingMode': basic.everythingMode,
            ...countedTargetParams(basic.countedTargets),
            ...targetCarryParams(basic),
          },
        ),
      );
      prevId = 'detect_1';
    } else if (targetLabels.isNotEmpty || basic.everythingMode) {
      builtNodes.add(
        FlowNode(
          id: 'detect_1',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.appOrSite,
          title: basic.everythingMode
              ? 'Every App'
              : uniqueTargetLabels.join(', '),
          summary: surfaces.isEmpty ? 'Opened or active' : surfaces.join(', '),
          targets: targetLabels,
          surfaces: surfaces,
          params: {
            'targetIds': targetIds,
            'everythingMode': basic.everythingMode,
            ...targetCarryParams(basic),
          },
        ),
      );
      prevId = 'detect_1';
    }

    if (basic.screenWatch) {
      builtNodes.add(
        FlowNode(
          id: 'detect_vision',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.screenVision,
          title: 'Adult Screen Check',
          summary: 'Categories: ${basic.visionCategories.join(', ')}',
          extensionId: 'lock-in.extension.vision.adult',
          extensionLabel: 'Vision',
          params: {'categories': basic.visionCategories.toList()},
        ),
      );
      if (prevId.isNotEmpty) {
        builtEdges.add(FlowEdge(fromId: prevId, toId: 'detect_vision'));
      }
      prevId = 'detect_vision';
    }

    if (basic.keywords.isNotEmpty) {
      builtNodes.add(
        FlowNode(
          id: 'detect_keywords',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.keywords,
          title: 'Keywords',
          summary: basic.keywords.join(', '),
          params: {
            'keywords': basic.keywords,
            if (basic.smartFilter) 'browserEnforcement': 'smart_filter',
            'scanScope': basic.keywordScanScope,
            'scanPackages': basic.keywordScanPackages,
            'exemptPackages': basic.keywordExemptPackages,
          },
        ),
      );
      if (prevId.isNotEmpty) {
        builtEdges.add(FlowEdge(fromId: prevId, toId: 'detect_keywords'));
      }
      prevId = 'detect_keywords';
    }

    if (basic.whenKind == BasicWhenKind.window) {
      builtNodes.add(
        FlowNode(
          id: 'cond_window',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.schedule,
          title: 'Schedule',
          summary: basic.formattedWindow,
          params: {
            'startMinute': basic.startMinute,
            'endMinute': basic.endMinute,
            'days': basic.days.toList()..sort(),
          },
        ),
      );
      if (prevId.isNotEmpty) {
        builtEdges.add(FlowEdge(fromId: prevId, toId: 'cond_window'));
      }
      prevId = 'cond_window';
    } else if (basic.whenKind == BasicWhenKind.cooldown) {
      builtNodes.add(
        FlowNode(
          id: 'cond_cooldown',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.cooldown,
          title: 'Cooldown',
          summary: '${basic.restMinutes}m rest after ${basic.useMinutes}m use',
          params: {
            'useMinutes': basic.useMinutes,
            'restMinutes': basic.restMinutes,
          },
        ),
      );
      if (prevId.isNotEmpty) {
        builtEdges.add(FlowEdge(fromId: prevId, toId: 'cond_cooldown'));
      }
      prevId = 'cond_cooldown';
    }

    for (var i = 0; i < basic.companionConditions.length; i++) {
      final comp = basic.companionConditions[i].copyWith(id: 'comp_$i');
      builtNodes.add(comp);
      if (prevId.isNotEmpty) {
        builtEdges.add(FlowEdge(fromId: prevId, toId: comp.id));
      }
      prevId = comp.id;
    }

    final punishKind = _flowKindForBasicAction(basic.action);
    final punishTitle = _titleForBasicAction(basic.action);
    final punishSummary = switch (basic.action) {
      BasicActionKind.ringAlarm =>
        'Protected · Until ${basic.alarmClearRule.toLowerCase()}',
      BasicActionKind.redirect =>
        basic.redirectTarget != null
            ? 'Send to ${basic.redirectTarget!.label}'
            : 'Choose redirect app',
      _ =>
        '${targetLabels.isEmpty ? 'Detected items' : targetLabels.join(', ')} · ${basic.duration.shortLabel}',
    };
    builtNodes.add(
      FlowNode(
        id: 'punish_1',
        category: FlowNodeCategory.punish,
        kind: punishKind,
        title: punishTitle,
        summary: punishSummary,
        matchDetectedTargets: targetLabels.isNotEmpty,
        targets: targetLabels,
        duration: basic.duration,
        alarmConfig: basic.action == BasicActionKind.ringAlarm
            ? basic.alarmConfig
            : null,
        redirectTarget: basic.action == BasicActionKind.redirect
            ? basic.redirectTarget
            : null,
        stopMedia: basic.stopMedia,
        abandonAudioFocus: basic.abandonAudioFocus,
        disableNotifications: basic.disableNotifications,
        notifyBuddy: basic.notifyBuddy,
        intention: basic.intention,
        params: {'pauseSeconds': basic.pauseSeconds},
      ),
    );
    if (prevId.isNotEmpty) {
      builtEdges.add(FlowEdge(fromId: prevId, toId: 'punish_1'));
    }

    return RuleFlowGraph(
      id: basic.id,
      title: basic.title.isEmpty ? 'New Flow' : basic.title,
      enabled: basic.enabled,
      nodes: builtNodes,
      edges: builtEdges,
      profileId: basic.profileId,
    );
  }

  /// Down-converts a simple flow back into [BasicRuleModel].
  BasicRuleModel toBasicModel() {
    final activeNodes = nodes.where((n) => !n.disabled).toList();
    final detect = activeNodes
        .where(
          (n) =>
              n.category == FlowNodeCategory.detect &&
              (n.kind == FlowNodeKind.appOrSite ||
                  n.kind == FlowNodeKind.usageQuota),
        )
        .firstOrNull;
    final punish = activeNodes
        .where((n) => n.category == FlowNodeCategory.punish)
        .firstOrNull;
    final schedule = activeNodes
        .where((n) => n.kind == FlowNodeKind.schedule)
        .firstOrNull;
    final cooldown = activeNodes
        .where((n) => n.kind == FlowNodeKind.cooldown)
        .firstOrNull;
    final vision = activeNodes
        .where((n) => n.kind == FlowNodeKind.screenVision)
        .firstOrNull;
    final kw = activeNodes
        .where((n) => n.kind == FlowNodeKind.keywords)
        .firstOrNull;
    final companions = activeNodes
        .where(
          (n) =>
              n.category == FlowNodeCategory.condition &&
              n.kind != FlowNodeKind.schedule &&
              n.kind != FlowNodeKind.cooldown,
        )
        .toList();

    final targets = _targetsFromNode(detect ?? punish);

    final quotaParams = detect?.kind == FlowNodeKind.usageQuota
        ? detect!.params
        : const <String, Object?>{};
    final whenKind = detect?.kind == FlowNodeKind.usageQuota
        ? (quotaParams['direction'] == 'goal'
              ? BasicWhenKind.goal
              : BasicWhenKind.limit)
        : (cooldown != null
              ? BasicWhenKind.cooldown
              : (schedule != null
                    ? BasicWhenKind.window
                    : BasicWhenKind.always));
    final limitMinutes = (quotaParams['limitMinutes'] as int?) ?? 30;
    final quotaMetric = whenKind == BasicWhenKind.goal
        ? 'minutes'
        : ((quotaParams['metric'] as String?) ?? 'minutes');
    final quotaWindow = (quotaParams['window'] as String?) ?? 'day';
    final rollingMinutes = (quotaParams['rollingMinutes'] as int?) ?? 60;
    final window = (schedule?.params['windows'] as List?)?.firstOrNull;
    final scheduleParams = window is Map ? window : schedule?.params;
    final startMin = (scheduleParams?['startMinute'] as int?) ?? 21 * 60;
    final endMin = (scheduleParams?['endMinute'] as int?) ?? 7 * 60;
    final daysList = (scheduleParams?['days'] as List?)?.cast<int>();

    return BasicRuleModel(
      id: id,
      title: title,
      enabled: enabled,
      targets: targets,
      everythingMode: (detect?.params['everythingMode'] as bool?) ?? false,
      screenWatch: vision != null,
      visionCategories: vision != null
          ? ((vision.params['categories'] as List?)?.cast<String>().toSet() ??
                const {'adult'})
          : const {'adult'},
      keywords: (kw?.params['keywords'] as List?)?.cast<String>() ?? const [],
      smartFilter: kw?.smartFilter ?? false,
      keywordScanScope: kw?.params['scanScope'] as String? ?? 'allExceptExempt',
      keywordScanPackages:
          (kw?.params['scanPackages'] as List?)?.cast<String>() ?? const [],
      keywordExemptPackages:
          (kw?.params['exemptPackages'] as List?)?.cast<String>() ?? const [],
      whenKind: whenKind,
      startMinute: startMin,
      endMinute: endMin,
      days: daysList != null ? daysList.toSet() : const {0, 1, 2, 3, 4, 5, 6},
      windowSummary: schedule?.summary ?? '',
      limitMinutes: limitMinutes,
      quotaMetric: quotaMetric,
      quotaWindow: quotaWindow == 'hour' || quotaWindow == 'rolling'
          ? quotaWindow
          : 'day',
      rollingMinutes: rollingMinutes,
      countMedia: quotaParams['countMedia'] == true,
      perApp: quotaParams['perApp'] == true,
      countedTargets: countedTargetsFromParams(quotaParams),
      useMinutes: (cooldown?.params['useMinutes'] as int?) ?? 20,
      restMinutes: (cooldown?.params['restMinutes'] as int?) ?? 10,
      companionConditions: companions,
      action: _basicActionForFlowKind(punish?.kind),
      redirectTarget: punish?.redirectTarget,
      duration: punish?.duration ?? const PunishmentDuration.minutes(15),
      pauseSeconds: (punish?.params['pauseSeconds'] as int?) ?? 15,
      stopMedia: punish?.stopMedia ?? false,
      abandonAudioFocus: punish?.abandonAudioFocus ?? false,
      disableNotifications: punish?.disableNotifications ?? false,
      alarmConfig: punish?.alarmConfig ?? const AlarmAudioConfig(),
      intention: punish?.intention ?? '',
      notifyBuddy: punish?.notifyBuddy ?? true,
      profileId: profileId,
    );
  }

  RuleFlowGraph replaceNode(FlowNode updated) {
    return copyWith(
      nodes: [for (final n in nodes) n.id == updated.id ? updated : n],
    );
  }

  /// True if adding an edge [fromId] → [toId] would create a cycle.
  bool wouldCreateCycle(String fromId, String toId) {
    if (fromId == toId) return true;
    final visited = <String>{};
    final stack = <String>[toId];
    while (stack.isNotEmpty) {
      final curr = stack.removeLast();
      if (curr == fromId) return true;
      if (!visited.add(curr)) continue;
      for (final e in edges) {
        if (e.fromId == curr) stack.add(e.toId);
      }
    }
    return false;
  }

  /// Whether this directed, typed connection can be added by the editor.
  bool canAddEdge(
    String fromId,
    String toId, {
    FlowEdgeKind kind = FlowEdgeKind.trigger,
  }) {
    final from = nodeById(fromId);
    final to = nodeById(toId);
    if (from == null ||
        to == null ||
        from.category == FlowNodeCategory.punish) {
      return false;
    }
    if (kind == FlowEdgeKind.clear &&
        (to.category != FlowNodeCategory.punish ||
            (from.category != FlowNodeCategory.condition &&
                from.category != FlowNodeCategory.logic))) {
      return false;
    }
    final edge = FlowEdge(fromId: fromId, toId: toId, kind: kind);
    return !edges.contains(edge) && !wouldCreateCycle(fromId, toId);
  }

  RuleFlowGraph addEdge(
    String fromId,
    String toId, {
    FlowEdgeKind kind = FlowEdgeKind.trigger,
  }) {
    if (!canAddEdge(fromId, toId, kind: kind)) return this;
    final nextNodes = kind == FlowEdgeKind.trigger
        ? [
            for (final n in nodes)
              if (n.id == toId && n.disabled)
                n.copyWith(disabled: false)
              else
                n,
          ]
        : nodes;
    return copyWith(
      nodes: nextNodes,
      edges: [
        ...edges,
        FlowEdge(fromId: fromId, toId: toId, kind: kind),
      ],
    );
  }

  RuleFlowGraph removeEdge(FlowEdge edge) {
    return copyWith(
      edges: [
        for (final e in edges)
          if (e != edge) e,
      ],
    );
  }

  RuleFlowGraph addNode(FlowNode node, {String? afterNodeId}) {
    final nextNodes = [...nodes, node];
    final nextEdges = [...edges];
    if (afterNodeId != null && nodeById(afterNodeId) != null) {
      nextEdges.add(FlowEdge(fromId: afterNodeId, toId: node.id));
    } else if (node.category == FlowNodeCategory.punish) {
      final upstream = nodes
          .where((n) => n.category != FlowNodeCategory.punish)
          .lastOrNull;
      if (upstream != null) {
        nextEdges.add(FlowEdge(fromId: upstream.id, toId: node.id));
      }
    } else if (node.category == FlowNodeCategory.detect) {
      final firstDownstream = nodes
          .where((n) => n.category != FlowNodeCategory.detect)
          .firstOrNull;
      if (firstDownstream != null) {
        nextEdges.add(FlowEdge(fromId: node.id, toId: firstDownstream.id));
      }
    } else {
      // Condition or Logic block: attach between last upstream and first punish
      // so new blocks are never left orphaned on the canvas.
      final firstPunish = nodes
          .where((n) => n.category == FlowNodeCategory.punish)
          .firstOrNull;
      final lastUpstream = nodes
          .where((n) => n.category != FlowNodeCategory.punish)
          .lastOrNull;
      if (lastUpstream != null && firstPunish != null) {
        final direct = FlowEdge(fromId: lastUpstream.id, toId: firstPunish.id);
        if (nextEdges.contains(direct)) {
          nextEdges.remove(direct);
          nextEdges.add(FlowEdge(fromId: lastUpstream.id, toId: node.id));
          nextEdges.add(FlowEdge(fromId: node.id, toId: firstPunish.id));
        } else {
          nextEdges.add(FlowEdge(fromId: node.id, toId: firstPunish.id));
        }
      } else if (lastUpstream != null) {
        nextEdges.add(FlowEdge(fromId: lastUpstream.id, toId: node.id));
      } else if (firstPunish != null) {
        nextEdges.add(FlowEdge(fromId: node.id, toId: firstPunish.id));
      }
    }
    return copyWith(nodes: nextNodes, edges: nextEdges);
  }

  /// Adds [node] as a parallel branch alongside [siblingId] (sharing parents/children).
  RuleFlowGraph addParallelBranch(FlowNode node, {required String siblingId}) {
    final incoming = edges.where((e) => e.toId == siblingId).toList();
    final outgoing = edges.where((e) => e.fromId == siblingId).toList();
    final nextEdges = [...edges];
    for (final e in incoming) {
      final wire = FlowEdge(fromId: e.fromId, toId: node.id, kind: e.kind);
      if (!nextEdges.contains(wire)) nextEdges.add(wire);
    }
    for (final e in outgoing) {
      final wire = FlowEdge(fromId: node.id, toId: e.toId, kind: e.kind);
      if (!nextEdges.contains(wire)) nextEdges.add(wire);
    }
    return copyWith(nodes: [...nodes, node], edges: nextEdges);
  }

  RuleFlowGraph removeNode(String nodeId) {
    // Rejoin a trigger chain, but never turn an early-clear link into a trigger.
    final incoming = edges
        .where((e) => e.toId == nodeId && e.kind == FlowEdgeKind.trigger)
        .map((e) => e.fromId)
        .toList();
    final outgoing = edges
        .where((e) => e.fromId == nodeId && e.kind == FlowEdgeKind.trigger)
        .map((e) => e.toId)
        .toList();
    final nextEdges = [
      for (final e in edges)
        if (e.fromId != nodeId && e.toId != nodeId) e,
    ];
    for (final from in incoming) {
      for (final to in outgoing) {
        final bridge = FlowEdge(fromId: from, toId: to);
        if (!nextEdges.contains(bridge)) nextEdges.add(bridge);
      }
    }
    return copyWith(
      nodes: [
        for (final n in nodes)
          if (n.id != nodeId) n,
      ],
      edges: nextEdges,
    );
  }

  RuleFlowGraph appendNode(FlowNode node) => addNode(node);

  RuleFlowGraph insertNodeOnEdge(FlowEdge edge, FlowNode node) {
    if (edge.kind != FlowEdgeKind.trigger || !edges.contains(edge)) return this;
    final nextEdges = [
      for (final existing in edges)
        if (existing != edge) existing,
      FlowEdge(fromId: edge.fromId, toId: node.id),
      FlowEdge(fromId: node.id, toId: edge.toId),
    ];
    return copyWith(nodes: [...nodes, node], edges: nextEdges);
  }

  RuleFlowGraph insertBetween({
    required String fromId,
    required String toId,
    required FlowNode node,
  }) => insertNodeOnEdge(FlowEdge(fromId: fromId, toId: toId), node);

  RuleFlowGraph copyWith({
    String? id,
    String? title,
    bool? enabled,
    List<FlowNode>? nodes,
    List<FlowEdge>? edges,
    String? profileId,
    String? deviceScopeMode,
    List<String>? deviceScopeIds,
    List<BasicTargetItem>? exceptions,
    bool? domainAllowlistMode,
    bool? blockAtDns,
    String? missingInputPolicy,
    int? missingInputMaxAgeMs,
    String? explanationHeadline,
    String? explanationDetail,
    String? explanationNext,
    bool? notifyBuddy,
  }) {
    return RuleFlowGraph(
      id: id ?? this.id,
      title: title ?? this.title,
      enabled: enabled ?? this.enabled,
      nodes: nodes ?? this.nodes,
      edges: edges ?? this.edges,
      profileId: profileId ?? this.profileId,
      deviceScopeMode: deviceScopeMode ?? this.deviceScopeMode,
      deviceScopeIds: deviceScopeIds ?? this.deviceScopeIds,
      exceptions: exceptions ?? this.exceptions,
      domainAllowlistMode: domainAllowlistMode ?? this.domainAllowlistMode,
      blockAtDns: blockAtDns ?? this.blockAtDns,
      missingInputPolicy: missingInputPolicy ?? this.missingInputPolicy,
      missingInputMaxAgeMs: missingInputMaxAgeMs ?? this.missingInputMaxAgeMs,
      explanationHeadline: explanationHeadline ?? this.explanationHeadline,
      explanationDetail: explanationDetail ?? this.explanationDetail,
      explanationNext: explanationNext ?? this.explanationNext,
      notifyBuddy: notifyBuddy ?? this.notifyBuddy,
    );
  }
}

FlowNodeKind _flowKindForBasicAction(BasicActionKind action) =>
    switch (action) {
      BasicActionKind.blockScreen => FlowNodeKind.blockScreen,
      BasicActionKind.closeApp => FlowNodeKind.closeApp,
      BasicActionKind.redirect => FlowNodeKind.redirect,
      BasicActionKind.ringAlarm => FlowNodeKind.ringAlarm,
      BasicActionKind.mindfulPause => FlowNodeKind.mindfulPause,
      BasicActionKind.suspendApp => FlowNodeKind.suspendApp,
      BasicActionKind.warnNotify => FlowNodeKind.notifyBuddy,
    };

String _titleForBasicAction(BasicActionKind action) => switch (action) {
  BasicActionKind.blockScreen => 'Block Apps',
  BasicActionKind.closeApp => 'Close App',
  BasicActionKind.redirect => 'Redirect',
  BasicActionKind.ringAlarm => 'Ring Alarm',
  BasicActionKind.mindfulPause => 'Mindful Pause',
  BasicActionKind.suspendApp => 'Suspend App',
  BasicActionKind.warnNotify => 'Notify',
};

Map<String, Object?> targetCarryParams(BasicRuleModel basic) => {
  ...targetMetaParams(basic.targets),
  'surfaceKeysByTarget': [
    for (final target in basic.targets) target.selectedSurfaces.join('\u001f'),
  ],
  'inAppByTarget': [
    for (final target in basic.targets) target.inAppBlocking ? '1' : '0',
  ],
};

List<BasicTargetItem> _targetsFromNode(FlowNode? node) {
  if (node == null) return const [];
  final params = node.params;
  final meta = params['targetMeta'];
  if ((meta is List && meta.isNotEmpty) || node.targets.isEmpty) {
    return targetMetaFromParams(params, fallbackLabels: node.targets);
  }
  final rawIds = _paramStrings(params['targetIds']);
  final kinds = _paramStrings(params['targetKinds']);
  final surfaces = _paramStrings(params['surfaceKeysByTarget']);
  final extensions = _paramStrings(params['targetExtensions']);
  final inApp = _paramStrings(params['inAppByTarget']);
  return [
    for (var i = 0; i < node.targets.length; i++)
      _carriedTarget(
        index: i,
        label: node.targets[i],
        rawIds: rawIds,
        carriedKinds: kinds,
        carriedSurfaces: surfaces,
        carriedExtensions: extensions,
        carriedInApp: inApp,
        legacySurfaces: node.surfaces,
      ),
  ];
}

/// The Basic action applies to the detect block's own targets.
bool _punishFollowsDetection(FlowNode detect, FlowNode punish) {
  if (punish.matchDetectedTargets) return true;
  final punishTargets = _targetsFromNode(punish);
  final detectTargets = _targetsFromNode(detect);
  // Every App with no exceptions stores an empty list on both blocks.
  // A listed exception set is the detect block's list, so the punishment
  // has to follow that detection instead of naming the exceptions itself.
  if (detect.params['everythingMode'] == true) {
    return punishTargets.isEmpty && detectTargets.isEmpty;
  }
  return _sameTargets(detectTargets, punishTargets) ||
      (punishTargets.isEmpty && detectTargets.isEmpty);
}

bool _sameTargets(List<BasicTargetItem> a, List<BasicTargetItem> b) {
  (String, String, String, bool, String) identity(BasicTargetItem target) => (
    target.id,
    target.kind.isEmpty ? 'app' : target.kind,
    target.extensionId ?? '',
    target.inAppBlocking,
    (target.selectedSurfaces.toSet().toList()..sort()).join('\u001f'),
  );
  final left = a.map(identity).toSet();
  final right = b.map(identity).toSet();
  return left.isNotEmpty &&
      left.length == right.length &&
      left.containsAll(right);
}

List<String>? _paramStrings(Object? raw) {
  if (raw is! List) return null;
  return [for (final item in raw) '$item'];
}

BasicTargetItem _carriedTarget({
  required int index,
  required String label,
  required List<String>? rawIds,
  required List<String>? carriedKinds,
  required List<String>? carriedSurfaces,
  required List<String>? carriedExtensions,
  required List<String>? carriedInApp,
  required List<String> legacySurfaces,
}) {
  final joined = carriedSurfaces != null && index < carriedSurfaces.length
      ? carriedSurfaces[index]
      : null;
  final surfaces = joined == null
      ? (carriedSurfaces == null && index == 0
            ? legacySurfaces
            : const <String>[])
      : (joined.isEmpty ? const <String>[] : joined.split('\u001f'));
  final flagged =
      carriedInApp != null &&
      index < carriedInApp.length &&
      carriedInApp[index] == '1';
  final extensionId =
      carriedExtensions != null &&
          index < carriedExtensions.length &&
          carriedExtensions[index].isNotEmpty
      ? carriedExtensions[index]
      : null;
  return BasicTargetItem(
    id: rawIds != null && index < rawIds.length ? rawIds[index] : label,
    label: label,
    kind: carriedKinds != null && index < carriedKinds.length
        ? carriedKinds[index]
        : '',
    selectedSurfaces: surfaces,
    inAppBlocking: flagged || surfaces.isNotEmpty,
    extensionId: extensionId,
  );
}

BasicActionKind _basicActionForFlowKind(FlowNodeKind? kind) => switch (kind) {
  FlowNodeKind.closeApp => BasicActionKind.closeApp,
  FlowNodeKind.redirect => BasicActionKind.redirect,
  FlowNodeKind.ringAlarm => BasicActionKind.ringAlarm,
  FlowNodeKind.mindfulPause => BasicActionKind.mindfulPause,
  FlowNodeKind.suspendApp => BasicActionKind.suspendApp,
  FlowNodeKind.notifyBuddy => BasicActionKind.warnNotify,
  _ => BasicActionKind.blockScreen,
};

List<String> _dedupeLabels(Iterable<String> labels) {
  final seen = <String>{};
  final out = <String>[];
  for (final raw in labels) {
    final trimmed = raw.trim();
    if (trimmed.isNotEmpty && seen.add(trimmed.toLowerCase())) {
      out.add(trimmed);
    }
  }
  return out;
}
