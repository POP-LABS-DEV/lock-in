import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_chip.dart';
import '../../../../type.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';

/// Inspect and remove existing links, or duplicate the selected branch.
class FlowNodeConnectionsSection extends StatelessWidget {
  const FlowNodeConnectionsSection({
    super.key,
    required this.node,
    required this.graph,
    required this.onRemoveEdge,
    this.onAddParallel,
  });

  final FlowNode node;
  final RuleFlowGraph graph;
  final ValueChanged<FlowEdge> onRemoveEdge;
  final VoidCallback? onAddParallel;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final incoming = graph.edges.where((e) => e.toId == node.id).toList();
    final outgoing = graph.edges.where((e) => e.fromId == node.id).toList();

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Divider(color: p.line, height: 1),
        const SizedBox(height: 16),
        Text(
          'CONNECTIONS & BRANCHING',
          style: LockinType.caption(p)
              .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
        ),
        const SizedBox(height: 8),
        if (incoming.isEmpty && outgoing.isEmpty) ...[
          Text('No connections yet.', style: LockinType.small(p)),
          const SizedBox(height: 10),
        ],
        if (incoming.isNotEmpty) ...[
          Text('Incoming wires', style: LockinType.small(p)),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final edge in incoming) _removeChip(edge, edge.fromId),
            ],
          ),
          const SizedBox(height: 10),
        ],
        if (outgoing.isNotEmpty) ...[
          Text('Outgoing wires', style: LockinType.small(p)),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final edge in outgoing) _removeChip(edge, edge.toId),
            ],
          ),
          const SizedBox(height: 10),
        ],
        if (onAddParallel != null)
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: '+ Add Parallel Branch',
              kind: LockinButtonKind.secondary,
              onPressed: onAddParallel,
            ),
          ),
      ],
    );
  }

  Widget _removeChip(FlowEdge edge, String otherId) {
    final title = graph.nodeById(otherId)?.title ?? otherId;
    final kind = edge.kind == FlowEdgeKind.clear ? 'Clear' : 'Trigger';
    return Tooltip(
      message: 'Remove $kind connection with $title',
      child: LockinChip(
        key: ValueKey(edge),
        label: '$title ($kind) ×',
        dense: true,
        selected: true,
        onTap: () => onRemoveEdge(edge),
      ),
    );
  }
}
