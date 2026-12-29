import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../lockin_button.dart';
import '../../../../type.dart';
import '../models/rule_flow_graph.dart';
import '../models/rule_flow_node.dart';

/// Selection actions or destination-picker instructions, outside the zoomed canvas.
class FlowConnectionBar extends StatelessWidget {
  const FlowConnectionBar({
    super.key,
    required this.source,
    required this.availableKinds,
    this.kind,
    this.onEdit,
    required this.onConnect,
    required this.onKindChanged,
    required this.onCancel,
  });

  final FlowNode source;
  final List<FlowEdgeKind> availableKinds;
  final FlowEdgeKind? kind;
  final VoidCallback? onEdit;
  final VoidCallback onConnect;
  final ValueChanged<FlowEdgeKind> onKindChanged;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final connecting = kind != null;
    return Material(
      color: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.card),
        side: BorderSide(color: palette.line),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Semantics(
                    liveRegion: connecting,
                    child: Text(
                      connecting
                          ? 'Choose where to connect ${source.title}'
                          : source.title,
                      maxLines: connecting ? 2 : 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette),
                    ),
                  ),
                ),
                if (connecting)
                  LockinButton(
                    key: const Key('flow-cancel-connect'),
                    label: 'Cancel',
                    kind: LockinButtonKind.quiet,
                    onPressed: onCancel,
                  )
                else ...[
                  if (onEdit != null)
                    LockinButton(
                      key: const Key('flow-edit-block'),
                      label: 'Edit',
                      kind: LockinButtonKind.quiet,
                      onPressed: onEdit,
                    ),
                  LockinButton(
                    key: const Key('flow-connect'),
                    label: 'Connect',
                    icon: Icons.link_rounded,
                    kind: LockinButtonKind.secondary,
                    compact: onEdit == null,
                    onPressed: availableKinds.isEmpty ? null : onConnect,
                  ),
                ],
              ],
            ),
            if (connecting)
              Wrap(
                spacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (availableKinds.length > 1)
                    for (final option in availableKinds)
                      ChoiceChip(
                        key: ValueKey('flow-kind-${option.name}'),
                        label: Text(
                          option == FlowEdgeKind.trigger ? 'Trigger' : 'Clear',
                        ),
                        selected: option == kind,
                        onSelected: (_) => onKindChanged(option),
                      )
                  else
                    Text(
                      kind == FlowEdgeKind.trigger ? 'Trigger' : 'Clear',
                      style: LockinType.small(palette),
                    ),
                  if (kind == FlowEdgeKind.clear)
                    Text(
                      'Ends the action early',
                      style: LockinType.caption(palette),
                    ),
                ],
              ),
          ],
        ),
      ),
    );
  }
}
