import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../notice_banner.dart';
import '../../type.dart';
import 'editor/flow_canvas_widgets.dart';
import 'minute_label.dart';
import 'rule_draft.dart';
import 'rule_signal.dart';

class RuleClockRow extends StatelessWidget {
  const RuleClockRow({
    super.key,
    required this.label,
    required this.value,
    required this.hint,
    required this.onTap,
  });

  final String label;
  final String value;
  final String hint;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => LockinCard(
    padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
    onTap: onTap,
    child: _metric(LockinPalette.of(context), label, value, hint, scale: true),
  );
}

class RuleMinuteRow extends StatelessWidget {
  const RuleMinuteRow({
    super.key,
    required this.label,
    required this.value,
    required this.hint,
    required this.onMinus,
    required this.onPlus,
  });

  final String label, value, hint;
  final VoidCallback onMinus, onPlus;

  @override
  Widget build(BuildContext context) {
    final col = _metric(LockinPalette.of(context), label, value, hint);
    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
      child: Row(
        children: [
          Expanded(child: col),
          RuleStepButton(icon: Icons.remove, onTap: onMinus),
          const SizedBox(width: 8),
          RuleStepButton(icon: Icons.add, onTap: onPlus),
        ],
      ),
    );
  }
}

Widget _metric(
  LockinPalette p,
  String label,
  String value,
  String hint, {
  bool scale = false,
}) {
  final text = Text(value, maxLines: 1, style: LockinType.numeral(p));
  return Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(label.toUpperCase(), style: LockinType.caption(p)),
      const SizedBox(height: 6),
      if (scale)
        FittedBox(
          fit: BoxFit.scaleDown,
          alignment: Alignment.centerLeft,
          child: text,
        )
      else
        text,
      const SizedBox(height: 4),
      Text(hint, style: LockinType.small(p)),
    ],
  );
}

class RuleStepButton extends StatelessWidget {
  const RuleStepButton({super.key, required this.icon, required this.onTap});

  final IconData icon;
  final VoidCallback onTap;
  static const _r = BorderRadius.all(Radius.circular(LockinRadius.control));

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: p.surfaceHigh,
      shape: RoundedRectangleBorder(
        borderRadius: _r,
        side: BorderSide(color: p.line),
      ),
      child: InkWell(
        onTap: onTap,
        borderRadius: _r,
        child: SizedBox(
          width: 40,
          height: 40,
          child: Icon(icon, color: p.text, size: 20),
        ),
      ),
    );
  }
}

Widget compactGateTheme(BuildContext context, Widget child) {
  final p = LockinPalette.of(context);
  return Theme(
    data: Theme.of(context).copyWith(
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: p.surfaceHigh,
          foregroundColor: p.text,
          disabledBackgroundColor: p.surfaceHigh.withValues(alpha: 0.45),
          disabledForegroundColor: p.faint,
          minimumSize: const Size(0, 28),
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          shape: const StadiumBorder(),
          textStyle: const TextStyle(
            fontFamily: 'Roboto',
            fontSize: 12.5,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    ),
    child: child,
  );
}

Widget gateDepthRail(LockinPalette p, int depth, Widget child) =>
    FlowBranchRail(depth: depth, child: child);

Widget gateNotBadge(LockinPalette p) => Container(
  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
  decoration: BoxDecoration(
    color: p.tint(p.danger, 0.16),
    borderRadius: BorderRadius.circular(LockinRadius.pill),
    border: Border.all(color: p.danger.withValues(alpha: 0.4)),
  ),
  child: Text('NOT', style: LockinType.caption(p).copyWith(color: p.danger)),
);

Widget gateAddPickerRow(
  void Function(GateAddKind kind) onPick,
  VoidCallback onPickNot,
) => FlowInsertPalette(onPick: onPick, onPickNot: onPickNot);

/// Categorized `INSERT BLOCK` palette (`Time & Usage`, `Logic`, `Signals`).
class FlowInsertPalette extends StatelessWidget {
  const FlowInsertPalette({
    super.key,
    required this.onPick,
    required this.onPickNot,
  });

  final void Function(GateAddKind kind) onPick;
  final VoidCallback onPickNot;

  static const _groups =
      <(String, List<(String, String, IconData, GateAddKind?)>)>[
        (
          'Time & Usage',
          [
            (
              'schedule',
              'Window',
              Icons.schedule_rounded,
              GateAddKind.schedule,
            ),
            (
              'quota',
              'Limit',
              Icons.hourglass_bottom_rounded,
              GateAddKind.quota,
            ),
            (
              'cooldown',
              'After use',
              Icons.timer_outlined,
              GateAddKind.cooldown,
            ),
          ],
        ),
        (
          'Logic',
          [
            ('all', 'ALL', Icons.join_inner_outlined, GateAddKind.all),
            ('any', 'ANY', Icons.join_full_outlined, GateAddKind.any),
            ('not', 'NOT', Icons.do_not_disturb_on_outlined, null),
            (
              'always',
              'Always',
              Icons.all_inclusive_rounded,
              GateAddKind.always,
            ),
          ],
        ),
        (
          'Signals',
          [('signal', 'Signal', Icons.sensors_outlined, GateAddKind.signal)],
        ),
      ];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.fromLTRB(10, 8, 10, 9),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: p.accent.withValues(alpha: 0.35)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(Icons.add_box_outlined, size: 13, color: p.accent),
              const SizedBox(width: 5),
              Text(
                'INSERT BLOCK',
                style: LockinType.caption(
                  p,
                ).copyWith(fontSize: 10, letterSpacing: 1.05, color: p.accent),
              ),
            ],
          ),
          const SizedBox(height: 6),
          for (var i = 0; i < _groups.length; i++) ...[
            if (i > 0) const SizedBox(height: 6),
            Text(
              _groups[i].$1,
              style: LockinType.small(p).copyWith(
                fontSize: 10.5,
                color: p.faint,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 4),
            Wrap(
              spacing: 6,
              runSpacing: 5,
              children: [
                for (final (k, lbl, icon, kind) in _groups[i].$2)
                  LockinChip(
                    key: Key('nested-add-$k'),
                    label: lbl,
                    icon: icon,
                    dense: true,
                    onTap: kind == null ? onPickNot : () => onPick(kind),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

Widget buildAddedGateCard(
  LockinPalette palette,
  int index,
  GateAddition addition,
  bool selected,
  List<RuleSignalChoice> signalChoices,
  VoidCallback onSelect,
  VoidCallback onRemove,
  ValueChanged<GateAddition> onEdit,
) {
  final titleStyle = LockinType.title(palette).copyWith(fontSize: 14.5);
  final childStyle = LockinType.small(palette)
      .copyWith(color: palette.text, fontWeight: FontWeight.w500);
  final (icon, color) = flowKindVisual(palette, addition.kind);
  return LockinCard(
    key: Key('nested-added-$index'),
    padding: const EdgeInsets.all(11),
    selected: selected,
    sideBar: selected ? color : color.withValues(alpha: 0.55),
    onTap: onSelect,
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            FlowNodeBadge(icon: icon, color: color),
            const SizedBox(width: 8),
            if (addition.negated) ...[
              gateNotBadge(palette),
              const SizedBox(width: 6),
            ],
            Expanded(child: Text(addition.label, style: titleStyle)),
            LockinButton(
              key: Key('nested-added-remove-$index'),
              label: 'Remove',
              kind: LockinButtonKind.secondary,
              onPressed: onRemove,
            ),
          ],
        ),
        if (addition.isGroup && addition.unfinished) ...[
          const SizedBox(height: 8),
          const NoticeBanner(message: 'This group needs a condition.'),
        ],
        if (addition.kind == GateAddKind.signal) ...[
          const SizedBox(height: 8),
          RuleSignalSection(
            choices: signalChoices,
            clauses: [if (addition.clause != null) addition.clause!],
            onChanged: (next) => onEdit(
              next.isEmpty
                  ? addition.copyWith(clearClause: true)
                  : addition.copyWith(clause: next.last),
            ),
          ),
        ],
        if (_addedMinuteRow(addition, onEdit) case final row?) ...[
          const SizedBox(height: 8),
          row,
        ],
        for (final child in addition.children) ...[
          const SizedBox(height: 4),
          FlowBranchRail(
            depth: 1,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
              decoration: BoxDecoration(
                color: palette.surfaceHigh.withValues(alpha: 0.5),
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: palette.line),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    flowKindVisual(palette, child.kind).$1,
                    size: 14,
                    color: flowKindVisual(palette, child.kind).$2,
                  ),
                  const SizedBox(width: 6),
                  Text(child.label, style: childStyle),
                ],
              ),
            ),
          ),
        ],
      ],
    ),
  );
}

Widget? _addedMinuteRow(GateAddition a, ValueChanged<GateAddition> onEdit) {
  final (l, m, h, s) = switch (a.kind) {
    GateAddKind.quota => (
      'Quota limit',
      a.limitMinutes,
      'This limit is only on the new block.',
      (int d) =>
          a.copyWith(limitMinutes: (a.limitMinutes + d * 5).clamp(5, 240)),
    ),
    GateAddKind.schedule => (
      'Window',
      a.endMinute,
      'Ends at ${minuteLabel(a.endMinute)} (stored schedule stays)',
      (int d) => a.copyWith(endMinute: (a.endMinute + d * 60).clamp(0, 1440)),
    ),
    GateAddKind.cooldown => (
      'After use',
      a.useMinutes,
      'Minutes of use before the wait.',
      (int d) => a.copyWith(useMinutes: (a.useMinutes + d * 5).clamp(5, 180)),
    ),
    _ => ('', -1, '', (int _) => a),
  };
  return m < 0
      ? null
      : RuleMinuteRow(
          label: l,
          value: '$m min',
          hint: h,
          onMinus: () => onEdit(s(-1)),
          onPlus: () => onEdit(s(1)),
        );
}
