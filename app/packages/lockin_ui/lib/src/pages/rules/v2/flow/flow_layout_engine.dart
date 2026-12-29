import 'dart:math' as math;
import 'dart:ui';

import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';

/// Positioned wire connecting two laid-out flow nodes.
class LaidOutEdge {
  const LaidOutEdge({
    required this.edge,
    required this.start,
    required this.end,
    required this.sourceCategory,
    required this.targetCategory,
  });

  final FlowEdge edge;
  final Offset start;
  final Offset end;
  final FlowNodeCategory sourceCategory;
  final FlowNodeCategory targetCategory;
}

/// Interactive `+` insertion button placed between vertical tiers.
class FlowInsertPort {
  const FlowInsertPort({required this.edge, required this.center});

  final FlowEdge edge;
  final Offset center;
}

/// Complete deterministic top-to-bottom geometry for a [RuleFlowGraph].
class FlowLayoutResult {
  const FlowLayoutResult({
    required this.canvasSize,
    required this.contentBounds,
    required this.nodeRects,
    required this.edges,
    required this.insertPorts,
  });

  final Size canvasSize;
  final Rect contentBounds;
  final Map<String, Rect> nodeRects;
  final List<LaidOutEdge> edges;
  final List<FlowInsertPort> insertPorts;
}

/// Pure top-to-bottom layered auto-layout engine for Lock-In Advanced Flows.
abstract final class FlowLayoutEngine {
  static FlowLayoutResult compute(
    RuleFlowGraph graph, {
    required double viewportWidth,
    bool compact = true,
  }) {
    if (graph.nodes.isEmpty) {
      return FlowLayoutResult(
        canvasSize: Size(math.max(360, viewportWidth), 480),
        contentBounds: Rect.zero,
        nodeRects: const {},
        edges: const [],
        insertPorts: const [],
      );
    }

    final nodeById = {for (final n in graph.nodes) n.id: n};
    final inDegree = {for (final n in graph.nodes) n.id: 0};
    final outgoing = {for (final n in graph.nodes) n.id: <String>[]};
    for (final e in graph.edges) {
      if (nodeById.containsKey(e.fromId) && nodeById.containsKey(e.toId)) {
        outgoing[e.fromId]!.add(e.toId);
        inDegree[e.toId] = (inDegree[e.toId] ?? 0) + 1;
      }
    }

    // Topological tier assignment: Detect sits at top, Punish sits at bottom,
    // and Condition/Logic nodes flow naturally at their true DAG depth so nested
    // Condition -> ALL -> ANY -> Punish trees lay out cleanly without inversions.
    final tierOf = <String, int>{};
    final queue = <String>[
      for (final n in graph.nodes)
        if ((inDegree[n.id] ?? 0) == 0) n.id,
    ];
    for (final id in queue) {
      tierOf[id] = _baseTier(nodeById[id]!.category);
    }
    var head = 0;
    while (head < queue.length) {
      final current = queue[head++];
      final currTier = tierOf[current] ?? 0;
      for (final next in outgoing[current]!) {
        final proposed = math.max(
          currTier + 1,
          _baseTier(nodeById[next]!.category),
        );
        tierOf[next] = math.max(tierOf[next] ?? 0, proposed);
        inDegree[next] = (inDegree[next] ?? 1) - 1;
        if (inDegree[next] == 0) {
          queue.add(next);
        }
      }
    }
    for (final n in graph.nodes) {
      tierOf.putIfAbsent(n.id, () => _baseTier(n.category));
    }
    // Push all punish nodes to at least the bottommost tier so actions align cleanly.
    var maxNonPunishTier = 0;
    for (final n in graph.nodes) {
      if (n.category != FlowNodeCategory.punish) {
        maxNonPunishTier = math.max(maxNonPunishTier, tierOf[n.id] ?? 0);
      }
    }
    for (final n in graph.nodes) {
      if (n.category == FlowNodeCategory.punish) {
        tierOf[n.id] = math.max(tierOf[n.id] ?? 1, maxNonPunishTier + 1);
      }
    }

    // Compact tier indices while preserving relative order.
    final sortedTierKeys = tierOf.values.toSet().toList()..sort();
    final tiers = <List<FlowNode>>[
      for (final key in sortedTierKeys)
        [
          for (final n in graph.nodes)
            if (tierOf[n.id] == key) n,
        ],
    ];

    final cardGapX = compact ? 18.0 : 28.0;
    final tierGapY = compact ? 64.0 : 84.0;
    final topPad = compact ? 24.0 : 48.0;
    final bottomPad = compact ? 132.0 : 168.0;
    final sidePad = compact ? 18.0 : 40.0;

    // Measure row widths to find total canvas width.
    var maxRowWidth = viewportWidth;
    final rowMetrics = <({List<Size> sizes, double totalWidth, double maxH})>[];
    for (final row in tiers) {
      final sizes = <Size>[
        for (final node in row) _sizeFor(node, row.length, compact),
      ];
      final totalWidth =
          sizes.fold<double>(0, (sum, s) => sum + s.width) +
          math.max(0, row.length - 1) * cardGapX;
      final maxH = sizes.fold<double>(0, (m, s) => math.max(m, s.height));
      maxRowWidth = math.max(maxRowWidth, totalWidth + sidePad * 2);
      rowMetrics.add((sizes: sizes, totalWidth: totalWidth, maxH: maxH));
    }

    final nodeRects = <String, Rect>{};
    var cursorY = topPad;
    for (var r = 0; r < tiers.length; r++) {
      final row = tiers[r];
      final metrics = rowMetrics[r];
      var cursorX = (maxRowWidth - metrics.totalWidth) / 2;
      for (var c = 0; c < row.length; c++) {
        final node = row[c];
        final sz = metrics.sizes[c];
        final topY = cursorY + (metrics.maxH - sz.height) / 2;
        nodeRects[node.id] = Rect.fromLTWH(cursorX, topY, sz.width, sz.height);
        cursorX += sz.width + cardGapX;
      }
      cursorY += metrics.maxH + (r < tiers.length - 1 ? tierGapY : bottomPad);
    }

    final laidOutEdges = <LaidOutEdge>[];
    final insertPorts = <FlowInsertPort>[];
    final portAnchors = <Offset>[];
    final edgeSet = graph.edges.toSet();
    for (final e in graph.edges) {
      final fromRect = nodeRects[e.fromId];
      final toRect = nodeRects[e.toId];
      final fromNode = nodeById[e.fromId];
      final toNode = nodeById[e.toId];
      if (fromRect == null ||
          toRect == null ||
          fromNode == null ||
          toNode == null) {
        continue;
      }
      final clear = e.kind == FlowEdgeKind.clear;
      final paired = edgeSet.contains(
        FlowEdge(
          fromId: e.fromId,
          toId: e.toId,
          kind: clear ? FlowEdgeKind.trigger : FlowEdgeKind.clear,
        ),
      );
      final lane = paired ? (clear ? 10.0 : -10.0) : 0.0;
      final start = Offset(fromRect.center.dx + lane, fromRect.bottom);
      final end = Offset(toRect.center.dx + lane, toRect.top);
      laidOutEdges.add(
        LaidOutEdge(
          edge: e,
          start: start,
          end: end,
          sourceCategory: fromNode.category,
          targetCategory: toNode.category,
        ),
      );
      if (clear) continue;
      final mid = Offset((start.dx + end.dx) / 2, (start.dy + end.dy) / 2);
      // Keep '+' on the wire and leave room between neighboring hit targets.
      final tooClose = portAnchors.any((p) => (p - mid).distance < 48);
      if (!tooClose &&
          ((start.dx - end.dx).abs() < 8 ||
              fromNode.category == FlowNodeCategory.condition ||
              fromNode.category == FlowNodeCategory.detect ||
              fromNode.category == FlowNodeCategory.logic)) {
        portAnchors.add(mid);
        insertPorts.add(FlowInsertPort(edge: e, center: mid));
      }
    }

    var minX = double.infinity;
    var minY = double.infinity;
    var maxX = double.negativeInfinity;
    var maxY = double.negativeInfinity;
    for (final rect in nodeRects.values) {
      if (rect.left < minX) minX = rect.left;
      if (rect.top < minY) minY = rect.top;
      if (rect.right > maxX) maxX = rect.right;
      if (rect.bottom > maxY) maxY = rect.bottom;
    }
    final contentBounds = minX.isFinite
        ? Rect.fromLTRB(minX, minY, maxX, maxY)
        : Rect.zero;

    return FlowLayoutResult(
      canvasSize: Size(maxRowWidth, math.max(540.0, cursorY)),
      contentBounds: contentBounds,
      nodeRects: nodeRects,
      edges: laidOutEdges,
      insertPorts: insertPorts,
    );
  }

  static int _baseTier(FlowNodeCategory category) => switch (category) {
    FlowNodeCategory.detect => 0,
    FlowNodeCategory.condition => 1,
    FlowNodeCategory.logic => 1,
    FlowNodeCategory.punish => 2,
  };

  static Size _sizeFor(FlowNode node, int siblings, bool compact) {
    if (node.isLogicPill) {
      return Size(compact ? 116.0 : 136.0, 38.0);
    }
    if (compact) {
      if (siblings >= 2) return const Size(166.0, 112.0);
      return const Size(242.0, 112.0);
    }
    if (siblings >= 2) return const Size(256.0, 118.0);
    return const Size(300.0, 118.0);
  }
}
