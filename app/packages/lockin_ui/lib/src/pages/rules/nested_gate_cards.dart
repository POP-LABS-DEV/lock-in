import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../type.dart';
import 'editor/flow_canvas_widgets.dart';
import 'nested_gate_widgets.dart';
import 'rule_draft.dart';
import 'rule_signal.dart';

export 'nested_gate_widgets.dart';

void _noop() {}

/// Cards for one stored group. This is a view of the saved gate, not a writer.
class NestedGateView {
  const NestedGateView({
    required this.group,
    required this.lines,
    this.writable = true,
  });

  final String group;
  final List<NestedGateLine> lines;
  final bool writable;
}

class NestedGateLine {
  const NestedGateLine({
    required this.title,
    this.detail = '',
    this.quotaLimit = false,
    this.depth = 0,
    this.root = -1,
  });

  final String title;
  final String detail;
  final bool quotaLimit;
  final int depth;
  final int root;
}

class NestedGateCards extends StatelessWidget {
  const NestedGateCards({
    super.key,
    required this.view,
    required this.limitMinutes,
    required this.order,
    required this.selectedLine,
    required this.copied,
    required this.canRedo,
    required this.reordered,
    required this.canRedoOrder,
    required this.onMinus,
    required this.onPlus,
    required this.onDuplicate,
    required this.onUndo,
    required this.onRedo,
    required this.onReorder,
    required this.onUndoOrder,
    required this.onRedoOrder,
    required this.childRemoved,
    required this.canRedoRemove,
    required this.onRemove,
    required this.onUndoRemove,
    required this.onRedoRemove,
    required this.additions,
    required this.signalChoices,
    required this.pickerOpen,
    required this.selectedAddition,
    required this.wrapNotAt,
    required this.onOpenAdd,
    required this.onPick,
    required this.onPickNot,
    required this.onSelectStored,
    required this.onSelectAdded,
    required this.onRemoveAdded,
    required this.onEditAdded,
  });

  final NestedGateView view;
  final int limitMinutes;
  final List<int> order;
  final int selectedLine;
  final bool copied;
  final bool canRedo;
  final bool reordered;
  final bool canRedoOrder;
  final VoidCallback onMinus;
  final VoidCallback onPlus;
  final VoidCallback onDuplicate;
  final VoidCallback onUndo;
  final VoidCallback onRedo;
  final void Function(int displayIndex) onReorder;
  final VoidCallback onUndoOrder;
  final VoidCallback onRedoOrder;
  final bool childRemoved;
  final bool canRedoRemove;
  final void Function(int displayIndex) onRemove;
  final VoidCallback onUndoRemove;
  final VoidCallback onRedoRemove;
  final List<GateAddition> additions;
  final List<RuleSignalChoice> signalChoices;
  final bool pickerOpen;
  final int? selectedAddition;
  final int wrapNotAt;
  final VoidCallback onOpenAdd;
  final void Function(GateAddKind kind) onPick;
  final VoidCallback onPickNot;
  final void Function(int stored) onSelectStored;
  final void Function(int index) onSelectAdded;
  final void Function(int index) onRemoveAdded;
  final void Function(int index, GateAddition next) onEditAdded;

  Widget _btn(String? key, String label, VoidCallback? fn) => LockinButton(
    key: key == null ? null : Key(key),
    label: label,
    kind: LockinButtonKind.secondary,
    onPressed: fn,
  );

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final history = _historyButtons();
    final stored = _storedLines(palette);
    final hasBody = stored.isNotEmpty || additions.isNotEmpty;
    return compactGateTheme(
      context,
      FlowCanvasFrame(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            FlowLogicHeader(
              group: view.group,
              writable: view.writable,
              onOpenAdd: onOpenAdd,
            ),
            if (view.writable && pickerOpen) ...[
              const SizedBox(height: 8),
              FlowInsertPalette(onPick: onPick, onPickNot: onPickNot),
            ],
            if (hasBody) const SizedBox(height: 8),
            ...stored,
            for (var i = 0; i < additions.length; i++) ...[
              if (stored.isNotEmpty || i > 0)
                FlowTrunkJoiner(group: view.group),
              buildAddedGateCard(
                palette,
                i,
                additions[i],
                selectedAddition == i,
                signalChoices,
                () => onSelectAdded(i),
                () => onRemoveAdded(i),
                (next) => onEditAdded(i, next),
              ),
            ],
            if (history.isNotEmpty) ...[
              const SizedBox(height: 8),
              Wrap(spacing: 6, runSpacing: 6, children: history),
            ],
          ],
        ),
      ),
    );
  }

  List<Widget> _storedLines(LockinPalette palette) => !view.writable
      ? [
          for (var i = 0; i < view.lines.length; i++) ...[
            if (i > 0 && view.lines[i].depth == 0)
              FlowTrunkJoiner(group: view.group),
            _nestedLine(palette, view.lines[i]),
          ],
        ]
      : [
          for (var d = 0; d < order.length; d++) ...[
            if (d > 0) FlowTrunkJoiner(group: view.group),
            if (order[d] >= 0 &&
                order[d] < view.lines.length &&
                view.lines[order[d]].depth == 0)
              _nestedLine(
                palette,
                view.lines[order[d]],
                selected: selectedAddition == null && order[d] == selectedLine,
                last: d == order.length - 1,
                onlyChild: order.length < 2,
                stored: order[d],
                onMove: () => onReorder(d),
                onRemove: () => onRemove(d),
              ),
            for (final line in view.lines)
              if (line.root == order[d] && line.depth > 0)
                _nestedLine(palette, line),
          ],
        ];

  List<Widget> _historyButtons() => [
    if (copied) _btn('nested-undo', 'Undo', onUndo),
    if (canRedo) _btn('nested-redo', 'Redo', onRedo),
    if (reordered) _btn('nested-reorder-undo', 'Undo', onUndoOrder),
    if (canRedoOrder) _btn('nested-reorder-redo', 'Redo', onRedoOrder),
    if (childRemoved) _btn('nested-remove-undo', 'Undo', onUndoRemove),
    if (canRedoRemove) _btn('nested-remove-redo', 'Redo', onRedoRemove),
  ];

  Widget _nestedLine(
    LockinPalette palette,
    NestedGateLine line, {
    bool selected = false,
    bool last = true,
    bool onlyChild = true,
    int stored = -1,
    VoidCallback onMove = _noop,
    VoidCallback onRemove = _noop,
  }) {
    final schedule = !line.quotaLimit && line.title == 'Schedule';
    final rootLine = view.writable && line.depth == 0;
    final suffix = line.quotaLimit
        ? 'quota'
        : (schedule && rootLine ? 'schedule' : null);
    final reorderKey = suffix == null ? null : 'nested-reorder-$suffix';
    final removeKey = suffix == null ? null : 'nested-remove-$suffix';
    final titleStyle = LockinType.title(palette).copyWith(fontSize: 14.5);
    final inlineActions = !line.quotaLimit && rootLine;
    final (nodeIcon, nodeColor) = flowNodeVisual(
      palette,
      line.title,
      quotaLimit: line.quotaLimit,
    );
    final nodeCard = LockinCard(
      key: line.quotaLimit
          ? const Key('nested-quota')
          : (suffix != null ? const Key('nested-schedule') : null),
      padding: EdgeInsets.symmetric(
        horizontal: 12,
        vertical: line.quotaLimit ? 11 : 9,
      ),
      selected: selected,
      sideBar: selected ? nodeColor : nodeColor.withValues(alpha: 0.5),
      onTap: stored < 0 ? null : () => onSelectStored(stored),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              FlowNodeBadge(icon: nodeIcon, color: nodeColor),
              const SizedBox(width: 8),
              if (wrapNotAt >= 0 && wrapNotAt == stored) ...[
                gateNotBadge(palette),
                const SizedBox(width: 6),
              ],
              Expanded(child: Text(line.title, style: titleStyle)),
              if (inlineActions) ...[
                _btn(reorderKey, 'Reorder', last ? null : onMove),
                const SizedBox(width: 6),
                _btn(removeKey, 'Remove', onlyChild ? null : onRemove),
              ],
            ],
          ),
          if (line.detail.isNotEmpty) ...[
            const SizedBox(height: 5),
            Padding(
              padding: const EdgeInsets.only(left: 34),
              child: schedule
                  ? Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                      decoration: BoxDecoration(
                        color: palette.tint(palette.info, 0.10),
                        borderRadius: BorderRadius.circular(8),
                        border: Border.all(
                          color: palette.info.withValues(alpha: 0.25),
                        ),
                      ),
                      child: Text(
                        line.detail,
                        style: LockinType.small(palette).copyWith(
                          color: palette.text,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    )
                  : Text(line.detail, style: LockinType.small(palette)),
            ),
          ],
          if (line.quotaLimit) ...[
            const SizedBox(height: 8),
            FlowCompactStepper(
              label: 'Quota limit',
              value: '$limitMinutes min',
              hint: 'The schedule stays stored.',
              onMinus: onMinus,
              onPlus: onPlus,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                _btn('nested-duplicate', 'Duplicate', onDuplicate),
                if (rootLine) ...[
                  _btn(reorderKey, 'Reorder', last ? null : onMove),
                  _btn(removeKey, 'Remove', onlyChild ? null : onRemove),
                ],
              ],
            ),
          ],
        ],
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        FlowBranchRail(depth: line.depth, child: nodeCard),
        if (line.quotaLimit && copied) ...[
          FlowTrunkJoiner(group: view.group),
          LockinCard(
            key: const Key('nested-quota-copy'),
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            sideBar: palette.accent.withValues(alpha: 0.45),
            child: Row(
              children: [
                FlowNodeBadge(
                  icon: Icons.hourglass_bottom_rounded,
                  color: palette.accent,
                ),
                const SizedBox(width: 8),
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text('Quota', style: LockinType.body(palette)),
                    Text('$limitMinutes min', style: LockinType.small(palette)),
                  ],
                ),
              ],
            ),
          ),
        ],
      ],
    );
  }
}
