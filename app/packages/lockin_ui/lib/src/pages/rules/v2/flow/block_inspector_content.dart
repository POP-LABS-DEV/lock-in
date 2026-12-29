import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_switch.dart';
import '../../../../type.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import 'flow_node_condition_editors.dart';
import 'flow_node_connections_section.dart';
import 'flow_node_punish_editor.dart';

/// Shared real interactive Block Inspector content used by BOTH the mobile
/// 75% translucent bottom sheet and the desktop docked 392px right panel.
class BlockInspectorContent extends StatelessWidget {
  const BlockInspectorContent({
    super.key,
    required this.node,
    required this.onChanged,
    this.metadata = const RuleEditorMetadata(),
    this.graph,
    this.onRemoveEdge,
    this.onAddParallel,
    this.onAddTarget,
    this.onPickAlarmTone,
  });

  final FlowNode node;
  final ValueChanged<FlowNode> onChanged;
  final RuleEditorMetadata metadata;
  final RuleFlowGraph? graph;
  final ValueChanged<FlowEdge>? onRemoveEdge;
  final VoidCallback? onAddParallel;
  final VoidCallback? onAddTarget;
  final VoidCallback? onPickAlarmTone;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Container(
              width: 38,
              height: 38,
              decoration: BoxDecoration(
                color: p.tone(node.tone).withValues(alpha: 0.14),
                borderRadius: BorderRadius.circular(11),
                border: Border.all(
                  color: p.tone(node.tone).withValues(alpha: 0.35),
                ),
              ),
              child: Icon(node.icon, size: 20, color: p.tone(node.tone)),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    node.title,
                    style: LockinType.hero(p).copyWith(fontSize: 20),
                  ),
                  if (node.extensionLabel != null)
                    Text(
                      '${node.extensionLabel} Extension',
                      style: LockinType.small(p).copyWith(
                        color: p.tone(node.tone),
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 18),
        if (node.warning.isNotEmpty) ...[
          Container(
            width: double.infinity,
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: p.danger.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: p.danger.withValues(alpha: 0.4)),
            ),
            child: Row(
              children: [
                Icon(Icons.error_outline_rounded, size: 16, color: p.danger),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    node.warning,
                    style: LockinType.small(p).copyWith(color: p.danger),
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 14),
        ],
        if (node.category == FlowNodeCategory.punish)
          FlowNodePunishEditor(
            node: node,
            metadata: metadata,
            onChanged: onChanged,
          )
        else
          FlowNodeConditionEditor(
            node: node,
            metadata: metadata,
            onChanged: onChanged,
          ),
        if (graph != null) ...[
          const SizedBox(height: 18),
          _BlockEnabledToggle(
            node: node,
            hasIncomingTrigger: graph!.hasIncomingTriggerEdge(node.id),
            onChanged: onChanged,
          ),
        ],
        if (graph != null && onRemoveEdge != null) ...[
          const SizedBox(height: 18),
          FlowNodeConnectionsSection(
            node: node,
            graph: graph!,
            onRemoveEdge: onRemoveEdge!,
            onAddParallel: onAddParallel,
          ),
        ],
      ],
    );
  }
}

class _BlockEnabledToggle extends StatelessWidget {
  const _BlockEnabledToggle({
    required this.node,
    required this.hasIncomingTrigger,
    required this.onChanged,
  });

  final FlowNode node;
  final bool hasIncomingTrigger;
  final ValueChanged<FlowNode> onChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final canToggle = node.disabled || !hasIncomingTrigger;
    final subtitle = node.disabled
        ? 'Disabled on canvas. Skipped when saving and ignored by Basic.'
        : hasIncomingTrigger
        ? 'Remove incoming Trigger arrows to disable this block.'
        : 'No incoming Trigger arrows. Turn off to keep on canvas without running.';
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
      decoration: BoxDecoration(
        color: node.disabled
            ? p.surfaceHigh.withValues(alpha: 0.45)
            : p.background.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  node.disabled ? 'Block disabled' : 'Enabled in flow',
                  style: LockinType.body(p)
                      .copyWith(fontWeight: FontWeight.w700, fontSize: 14.5),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: LockinType.small(p)
                      .copyWith(fontSize: 12.5, height: 1.35),
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          LockinSwitch(
            key: const Key('inspector-disable-block'),
            value: !node.disabled,
            onChanged: canToggle
                ? (enabled) => onChanged(node.copyWith(disabled: !enabled))
                : null,
          ),
        ],
      ),
    );
  }
}
