import 'dart:ui';

import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_pill.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';
import 'block_inspector_content.dart';

/// Mobile 75%-height, ~10% see-through frosted glass Block Inspector overlay.
///
/// Leaves the top 25% of the live Flow Canvas visible and softly blurs the
/// canvas behind the ~90%-opaque dark glass panel.
class BlockInspectorSheet extends StatelessWidget {
  const BlockInspectorSheet({
    super.key,
    required this.node,
    required this.onChanged,
    required this.onClose,
    this.metadata = const RuleEditorMetadata(),
    this.graph,
    this.onRemoveEdge,
    this.onAddParallel,
    this.onDelete,
    this.onAddTarget,
    this.onPickAlarmTone,
    this.heightFraction = 0.75,
  });

  final FlowNode node;
  final ValueChanged<FlowNode> onChanged;
  final VoidCallback onClose;
  final RuleEditorMetadata metadata;
  final RuleFlowGraph? graph;
  final ValueChanged<FlowEdge>? onRemoveEdge;
  final VoidCallback? onAddParallel;
  final VoidCallback? onDelete;
  final VoidCallback? onAddTarget;
  final VoidCallback? onPickAlarmTone;
  final double heightFraction;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final badgeLabel = switch (node.category) {
      FlowNodeCategory.detect => 'Detection Block',
      FlowNodeCategory.logic => 'Logic Block',
      FlowNodeCategory.condition => 'Condition Block',
      FlowNodeCategory.punish => 'Punishment Block',
    };

    return Stack(
      children: [
        // Subtle scrim over top 25% — tapping dismisses the inspector.
        Positioned.fill(
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: onClose,
            child: ColoredBox(color: Colors.black.withValues(alpha: 0.28)),
          ),
        ),
        Align(
          alignment: Alignment.bottomCenter,
          child: FractionallySizedBox(
            heightFactor: heightFraction,
            widthFactor: 1.0,
            child: ClipRRect(
              borderRadius: const BorderRadius.vertical(
                top: Radius.circular(26),
              ),
              child: BackdropFilter(
                filter: ImageFilter.blur(sigmaX: 12, sigmaY: 12),
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: palette.surface.withValues(alpha: 0.90),
                    border: Border(
                      top: BorderSide(
                        color: palette.text.withValues(alpha: 0.12),
                        width: 1,
                      ),
                    ),
                    boxShadow: [
                      BoxShadow(
                        color: Colors.black.withValues(alpha: 0.52),
                        blurRadius: 36,
                        offset: const Offset(0, -12),
                      ),
                    ],
                  ),
                  child: Column(
                    children: [
                      const SizedBox(height: 10),
                      Container(
                        width: 40,
                        height: 4,
                        decoration: BoxDecoration(
                          color: palette.text.withValues(alpha: 0.22),
                          borderRadius: BorderRadius.circular(
                            LockinRadius.pill,
                          ),
                        ),
                      ),
                      Padding(
                        padding: const EdgeInsets.fromLTRB(20, 14, 12, 8),
                        child: Row(
                          children: [
                            LockinPill(
                              label: badgeLabel,
                              tone: node.tone,
                              dot: true,
                            ),
                            const Spacer(),
                            if (onDelete != null)
                              IconButton(
                                key: const Key('inspector-delete'),
                                onPressed: onDelete,
                                icon: Icon(
                                  Icons.delete_outline_rounded,
                                  color: palette.muted,
                                  size: 20,
                                ),
                                constraints: const BoxConstraints.tightFor(
                                  width: 38,
                                  height: 38,
                                ),
                              ),
                            IconButton(
                              key: const Key('inspector-close'),
                              onPressed: onClose,
                              icon: Icon(
                                Icons.close_rounded,
                                color: palette.muted,
                                size: 21,
                              ),
                              constraints: const BoxConstraints.tightFor(
                                width: 38,
                                height: 38,
                              ),
                            ),
                          ],
                        ),
                      ),
                      Expanded(
                        child: SingleChildScrollView(
                          padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
                          child: BlockInspectorContent(
                            node: node,
                            metadata: metadata,
                            graph: graph,
                            onRemoveEdge: onRemoveEdge,
                            onAddParallel: onAddParallel,
                            onChanged: onChanged,
                            onAddTarget: onAddTarget,
                            onPickAlarmTone: onPickAlarmTone,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
