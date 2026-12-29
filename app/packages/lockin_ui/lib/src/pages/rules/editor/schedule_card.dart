import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../../colors.dart';
import '../../../components/clock_picker.dart';
import '../../../lockin_chip.dart';
import '../../../notice_banner.dart';
import '../../../type.dart';
import '../../../value_picker.dart';
import '../../../weekday_strip.dart';
import '../minute_label.dart';
import '../quota_options_section.dart';
import '../rule_editor_screen.dart';
import 'editor_card.dart';
import 'rule_editor_controller.dart';

/// Schedule, quota, cooldown, and nested gate card.
class ScheduleCard extends StatelessWidget {
  const ScheduleCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  static const _whenLabels = ['Always', 'Window', 'Limit', 'After use'];
  static const _cooldownPresets = [5, 10, 15, 20, 30, 45, 60, 90, 120, 180];

  void _set(VoidCallback fn) => controller.update(fn);

  BoxDecoration _panel(LockinPalette p, [double r = LockinRadius.control]) =>
      BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(r),
        border: Border.all(color: p.line),
      );

  @override
  Widget build(BuildContext context) {
    final c = controller;
    final adv = c.mode == EditorMode.advanced;
    final trailing = adv
        ? null
        : (screen.whenEditable && c.when == 1
              ? _windowSpan(c.startMinute, c.endMinute)
              : _whenLabels[c.when.clamp(0, 3)]);
    return EditorCard(
      title: adv ? 'Condition logic' : 'Schedule',
      trailing: trailing,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [if (adv) _advancedWhen() else ..._basicWhen(context)],
      ),
    );
  }

  List<Widget> _basicWhen(BuildContext context) {
    final p = LockinPalette.of(context);
    final c = controller;
    return [
      Container(
        padding: const EdgeInsets.all(3),
        decoration: _panel(p, LockinRadius.pill),
        child: Row(
          children: [
            for (var i = 0; i < _whenLabels.length; i++)
              Expanded(
                child: _WhenSegment(
                  label: _whenLabels[i],
                  selected: screen.whenEditable && c.when == i,
                  onTap: screen.whenEditable
                      ? () => _set(() => c.when = i)
                      : null,
                ),
              ),
          ],
        ),
      ),
      const SizedBox(height: 10),
      if (!screen.whenEditable) ...[
        const NoticeBanner(message: 'This condition stays as stored.'),
        const SizedBox(height: 8),
        LockinChip(
          key: const Key('open-advanced'),
          label: 'Open Advanced',
          icon: Icons.account_tree_outlined,
          onTap: () => c.setMode(EditorMode.advanced),
        ),
      ] else
        ..._whenDetails(context, p),
      if (screen.nestedGate != null) ...[
        const SizedBox(height: 8),
        _gateCards(screen.nestedGate!),
      ],
    ];
  }

  Widget _advancedWhen() {
    if (screen.nestedGate case final gate?) return _gateCards(gate);
    final c = controller;
    final line = switch (c.when) {
      1 => NestedGateLine(
        title: 'Schedule',
        detail: '${minuteLabel(c.startMinute)} to ${minuteLabel(c.endMinute)}',
      ),
      2 => const NestedGateLine(title: 'Quota', quotaLimit: true),
      3 => NestedGateLine(title: 'After use', detail: '${c.useMinutes} min'),
      _ => const NestedGateLine(title: 'Always', detail: 'Stored'),
    };
    return _gateCards(NestedGateView(group: 'ALL', lines: [line]));
  }

  Widget _gateCards(NestedGateView view) {
    final c = controller;
    final order = c.lineOrder.isEmpty && view.lines.isNotEmpty
        ? const [0]
        : c.lineOrder;
    return NestedGateCards(
      view: view,
      limitMinutes: c.limitMinutes,
      order: order,
      selectedLine: c.selectedLine,
      copied: c.quotaCopy,
      canRedo: c.quotaRedo,
      reordered: c.reordered,
      canRedoOrder: c.reorderRedo,
      onReorder: c.reorderLater,
      onUndoOrder: c.undoReorder,
      onRedoOrder: c.redoReorder,
      childRemoved: c.childRemoved,
      canRedoRemove: c.removeRedo,
      onRemove: c.removeAt,
      onUndoRemove: c.undoRemove,
      onRedoRemove: c.redoRemove,
      onMinus: () => _stepLimit(-1, floor: 5),
      onPlus: () => _stepLimit(1, floor: 5),
      onDuplicate: c.duplicateQuota,
      onUndo: c.undoDuplicateQuota,
      onRedo: c.redoDuplicateQuota,
      additions: c.additions,
      signalChoices: screen.signalChoices,
      pickerOpen: c.addPicker,
      selectedAddition: c.selectedAddition,
      wrapNotAt: c.wrapNotAt,
      onOpenAdd: c.toggleAdd,
      onPick: c.pickKind,
      onPickNot: c.pickNot,
      onSelectStored: c.selectStored,
      onSelectAdded: (i) => _set(() => c.selectedAddition = i),
      onRemoveAdded: c.removeAdded,
      onEditAdded: c.editAdded,
    );
  }

  List<Widget> _whenDetails(BuildContext context, LockinPalette p) {
    final c = controller;
    final opens = c.quotaMetric == QuotaMetric.QUOTA_METRIC_OPENS;
    final goal = c.quotaDirection == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
    return switch (c.when) {
      0 => const [NoticeBanner(message: 'The rule runs all day, every day.')],
      1 => [
        _windowRangeBox(context, p),
        const SizedBox(height: 8),
        WeekdayStrip(
          selected: c.days,
          onToggle: (day) => _set(() {
            if (!c.days.remove(day)) c.days.add(day);
          }),
        ),
      ],
      2 => [
        RuleMinuteRow(
          label: 'Each day',
          value: opens ? '${c.limitMinutes} opens' : '${c.limitMinutes} min',
          hint: goal
              ? 'Blocks until goal is reached'
              : 'Resets at your usage day boundary',
          onMinus: () => _stepLimit(-1),
          onPlus: () => _stepLimit(1),
        ),
        QuotaOptionsSection(
          metric: c.quotaMetric,
          window: c.quotaWindow,
          rollingMinutes: c.quotaRollingMinutes,
          direction: c.quotaDirection,
          pool: c.quotaPool,
          countMedia: c.quotaCountMedia,
          goalTargets: c.goalTargets,
          onMetricChanged: (m) => _set(() => c.quotaMetric = m),
          onWindowChanged: (w) => _set(() => c.quotaWindow = w),
          onRollingMinutesChanged: (m) => _set(() => c.quotaRollingMinutes = m),
          onDirectionChanged: (d) => _set(() => c.quotaDirection = d),
          onPoolChanged: (pool) => _set(() => c.quotaPool = pool),
          onCountMediaChanged: (v) => _set(() => c.quotaCountMedia = v),
          onPickGoalTargets: screen.onPickGoalTargets == null
              ? null
              : () => unawaited(c.pickGoalTargets()),
          editable: screen.whenEditable,
        ),
      ],
      _ => [
        _picker(p, 'Use', 'Then the rule fires', c.useMinutes, (v) {
          _set(() => c.useMinutes = v);
        }),
        const SizedBox(height: 10),
        _picker(p, 'Rest', 'Before it can open again', c.restMinutes, (v) {
          _set(() => c.restMinutes = v);
        }),
      ],
    };
  }

  Widget _windowRangeBox(BuildContext context, LockinPalette p) {
    final c = controller;
    return Container(
      decoration: _panel(p),
      clipBehavior: Clip.antiAlias,
      child: Row(
        children: [
          _clockTile(context, p, 'Starts', c.startMinute, true),
          Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.arrow_forward_rounded, size: 15, color: p.accent),
              const SizedBox(height: 2),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                decoration: BoxDecoration(
                  color: p.tint(p.accent, 0.14),
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                ),
                child: Text(
                  _windowSpan(c.startMinute, c.endMinute),
                  style: LockinType.small(p).copyWith(
                    fontSize: 10,
                    fontWeight: FontWeight.w700,
                    color: p.accent,
                  ),
                ),
              ),
            ],
          ),
          _clockTile(context, p, 'Ends', c.endMinute, false),
        ],
      ),
    );
  }

  Widget _clockTile(
    BuildContext context,
    LockinPalette p,
    String label,
    int minute,
    bool isStart,
  ) => Expanded(
    child: InkWell(
      onTap: () => unawaited(_pickMinute(context, isStart)),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
        child: Column(
          crossAxisAlignment: isStart
              ? CrossAxisAlignment.start
              : CrossAxisAlignment.end,
          children: [
            Text(
              label.toUpperCase(),
              style: LockinType.caption(p).copyWith(fontSize: 10),
            ),
            const SizedBox(height: 2),
            FittedBox(
              fit: BoxFit.scaleDown,
              alignment: isStart ? Alignment.centerLeft : Alignment.centerRight,
              child: Text(
                minuteLabel(minute),
                maxLines: 1,
                style: LockinType.numeral(p).copyWith(fontSize: 20),
              ),
            ),
          ],
        ),
      ),
    ),
  );

  void _stepLimit(int direction, {int floor = 1}) {
    final opens = controller.quotaMetric == QuotaMetric.QUOTA_METRIC_OPENS;
    final step = floor == 1 && opens ? 1 : 5;
    final next = (controller.limitMinutes + direction * step).clamp(floor, 240);
    _set(() => controller.limitMinutes = next);
  }

  Widget _picker(
    LockinPalette p,
    String title,
    String hint,
    int selected,
    ValueChanged<int> onChanged,
  ) {
    final clamped = selected.clamp(5, 180);
    final values = _cooldownPresets.contains(clamped)
        ? _cooldownPresets
        : ([..._cooldownPresets, clamped]..sort());
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Text(title.toUpperCase(), style: LockinType.caption(p)),
            Text(hint, style: LockinType.small(p)),
          ],
        ),
        const SizedBox(height: 6),
        ValuePicker<int>(
          values: values,
          selected: clamped,
          label: (v) => '$v min',
          onChanged: onChanged,
        ),
      ],
    );
  }

  Future<void> _pickMinute(BuildContext context, bool start) async {
    final c = controller;
    final picked = await pickClock(
      context,
      start ? c.startMinute : c.endMinute,
    );
    if (!context.mounted || picked == null) return;
    _set(() => start ? c.startMinute = picked : c.endMinute = picked);
  }
}

String _windowSpan(int start, int end) {
  final overnight = end <= start;
  final mins = overnight ? (1440 - start + end) : (end - start);
  if (mins <= 0 || mins == 1440) return '24h';
  final h = mins ~/ 60;
  final m = mins % 60;
  final span = m == 0 ? '${h}h' : (h == 0 ? '${m}m' : '${h}h ${m}m');
  return overnight ? '$span overnight' : span;
}

class _WhenSegment extends LockinChip {
  const _WhenSegment({
    required super.label,
    required super.selected,
    required super.onTap,
  }) : super(dense: true);

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final fg = selected ? p.onAccent : (onTap != null ? p.text : p.faint);
    return Material(
      color: selected ? p.accent : Colors.transparent,
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 6),
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: Text(
              label,
              maxLines: 1,
              style: LockinType.small(
                p,
              ).copyWith(fontSize: 12, fontWeight: FontWeight.w600, color: fg),
            ),
          ),
        ),
      ),
    );
  }
}
