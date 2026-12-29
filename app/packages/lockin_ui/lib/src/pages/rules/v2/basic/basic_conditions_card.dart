import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/clock_picker.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_card.dart';
import '../../../../section_label.dart';
import '../../../../type.dart';
import '../../../../weekday_strip.dart';
import '../../minute_label.dart';
import '../flow/flow_node_condition_editors.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../models/rule_flow_node.dart';
import 'quota_scope_section.dart';

/// Card 2 of Basic Mode: interactive Schedule/Limit/Cooldown (sliders + custom input)
/// plus inline installed-extension companion configurators.
class BasicConditionsCard extends StatefulWidget {
  const BasicConditionsCard({
    super.key,
    required this.model,
    required this.metadata,
    required this.onModelChanged,
    this.onAddCondition,
    required this.onRemoveCondition,
  });

  final BasicRuleModel model;
  final RuleEditorMetadata metadata;
  final ValueChanged<BasicRuleModel> onModelChanged;
  final VoidCallback? onAddCondition;
  final ValueChanged<String> onRemoveCondition;

  @override
  State<BasicConditionsCard> createState() => _BasicConditionsCardState();
}

class _BasicConditionsCardState extends State<BasicConditionsCard> {
  String? _expandedConditionId;

  static const _useStops = <int>[5, 10, 15, 20, 30, 45, 60, 90, 120];
  static const _restStops = <int>[5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final model = widget.model;

    return LockinCard(
      padding: const EdgeInsets.all(18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              const Expanded(child: SectionLabel(text: 'When & Conditions')),
              if (widget.onAddCondition != null)
                _AddPill(label: '+ Extension', onTap: widget.onAddCondition!),
            ],
          ),
          const SizedBox(height: 12),
          Container(
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(
              color: p.background,
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: Border.all(color: p.line),
            ),
            child: Row(
              children: [
                for (final entry in const [
                  (BasicWhenKind.always, 'Always'),
                  (BasicWhenKind.window, 'Window'),
                  (BasicWhenKind.limit, 'Limit'),
                  (BasicWhenKind.goal, 'Goal'),
                  (BasicWhenKind.cooldown, 'After use'),
                ])
                  Expanded(
                    child: GestureDetector(
                      onTap: () => widget.onModelChanged(
                        model.copyWith(
                          whenKind: entry.$1,
                          quotaMetric: entry.$1 == BasicWhenKind.goal
                              ? 'minutes'
                              : model.quotaMetric,
                        ),
                      ),
                      child: AnimatedContainer(
                        duration: const Duration(milliseconds: 160),
                        padding: const EdgeInsets.symmetric(vertical: 9),
                        decoration: BoxDecoration(
                          color: model.whenKind == entry.$1
                              ? p.accent
                              : Colors.transparent,
                          borderRadius: BorderRadius.circular(
                            LockinRadius.pill,
                          ),
                        ),
                        alignment: Alignment.center,
                        child: FittedBox(
                          fit: BoxFit.scaleDown,
                          child: Text(
                            entry.$2,
                            maxLines: 1,
                            style: LockinType.small(p).copyWith(
                              fontSize: 13,
                              fontWeight: FontWeight.w700,
                              color: model.whenKind == entry.$1
                                  ? p.onAccent
                                  : p.muted,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
          if (model.whenKind == BasicWhenKind.window) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: _ClockButton(
                    label: 'From',
                    value: minuteLabel(model.startMinute),
                    onTap: () async {
                      final picked = await pickClock(
                        context,
                        model.startMinute,
                      );
                      if (picked != null) {
                        widget.onModelChanged(
                          model.copyWith(
                            startMinute: picked,
                            windowSummary: '',
                          ),
                        );
                      }
                    },
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: _ClockButton(
                    label: 'Until',
                    value: minuteLabel(model.endMinute),
                    onTap: () async {
                      final picked = await pickClock(context, model.endMinute);
                      if (picked != null) {
                        widget.onModelChanged(
                          model.copyWith(endMinute: picked, windowSummary: ''),
                        );
                      }
                    },
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            WeekdayStrip(
              selected: model.days,
              onToggle: (day) {
                final next = {...model.days};
                if (next.contains(day) && next.length > 1) {
                  next.remove(day);
                } else {
                  next.add(day);
                }
                widget.onModelChanged(model.copyWith(days: next));
              },
            ),
          ] else if (model.whenKind == BasicWhenKind.limit ||
              model.whenKind == BasicWhenKind.goal) ...[
            const SizedBox(height: 14),
            QuotaScopeSection(
              goal: model.whenKind == BasicWhenKind.goal,
              metric: model.quotaMetric,
              limitMinutes: model.limitMinutes,
              window: model.quotaWindow,
              rollingMinutes: model.rollingMinutes,
              perApp: model.perApp,
              countMedia: model.countMedia,
              counted: model.countedTargets,
              blocked: model.targets,
              everythingMode: model.everythingMode,
              onPickCounted: widget.metadata.onPickTargets,
              onChanged: (next) => widget.onModelChanged(
                model.copyWith(
                  quotaMetric: next.metric,
                  limitMinutes: next.limitMinutes,
                  quotaWindow: next.window,
                  rollingMinutes: next.rollingMinutes,
                  perApp: next.perApp,
                  countMedia: next.countMedia,
                  countedTargets: next.counted,
                ),
              ),
            ),
          ] else if (model.whenKind == BasicWhenKind.cooldown) ...[
            const SizedBox(height: 14),
            CustomValueSlider(
              title: 'Allow continuous use',
              values: _useStops,
              selected: model.useMinutes,
              label: formatMinutesShort,
              unit: 'min',
              minCustom: 1,
              maxCustom: 480,
              onChanged: (v) =>
                  widget.onModelChanged(model.copyWith(useMinutes: v)),
            ),
            const SizedBox(height: 12),
            CustomValueSlider(
              title: 'Then enforce break',
              values: _restStops,
              selected: model.restMinutes,
              label: formatMinutesShort,
              unit: 'min',
              minCustom: 1,
              maxCustom: 1440,
              onChanged: (v) =>
                  widget.onModelChanged(model.copyWith(restMinutes: v)),
            ),
          ],
          if (model.companionConditions.isNotEmpty) ...[
            const SizedBox(height: 16),
            Divider(color: p.line, height: 1),
            const SizedBox(height: 12),
            Text(
              'EXTENSION & CONTEXT CONDITIONS',
              style: LockinType.caption(p)
                  .copyWith(fontSize: 11, letterSpacing: 1.0, color: p.muted),
            ),
            const SizedBox(height: 10),
            for (final cond in model.companionConditions) ...[
              _CompanionConditionCard(
                node: cond,
                metadata: widget.metadata,
                expanded: _expandedConditionId == cond.id,
                onToggleExpand: () => setState(() {
                  _expandedConditionId = _expandedConditionId == cond.id
                      ? null
                      : cond.id;
                }),
                onChanged: (updated) {
                  widget.onModelChanged(
                    model.copyWith(
                      companionConditions: [
                        for (final c in model.companionConditions)
                          c.id == updated.id ? updated : c,
                      ],
                    ),
                  );
                },
                onRemove: () => widget.onRemoveCondition(cond.id),
              ),
              const SizedBox(height: 10),
            ],
          ],
        ],
      ),
    );
  }
}

class _CompanionConditionCard extends StatelessWidget {
  const _CompanionConditionCard({
    required this.node,
    required this.metadata,
    required this.expanded,
    required this.onToggleExpand,
    required this.onChanged,
    required this.onRemove,
  });

  final FlowNode node;
  final RuleEditorMetadata metadata;
  final bool expanded;
  final VoidCallback onToggleExpand;
  final ValueChanged<FlowNode> onChanged;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(
          color: expanded ? p.accent.withValues(alpha: 0.55) : p.line,
        ),
      ),
      child: Column(
        children: [
          InkWell(
            borderRadius: BorderRadius.circular(14),
            onTap: onToggleExpand,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(14, 12, 8, 12),
              child: Row(
                children: [
                  Container(
                    width: 34,
                    height: 34,
                    decoration: BoxDecoration(
                      color: p.accent.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(9),
                    ),
                    child: Icon(node.icon, size: 18, color: p.accent),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          node.title,
                          style: LockinType.body(p).copyWith(
                            fontWeight: FontWeight.w700,
                            fontSize: 14.5,
                          ),
                        ),
                        Text(
                          node.summary,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.small(p),
                        ),
                      ],
                    ),
                  ),
                  Icon(
                    expanded ? Icons.expand_less_rounded : Icons.tune_rounded,
                    size: 18,
                    color: p.accent,
                  ),
                  IconButton(
                    onPressed: onRemove,
                    icon: Icon(Icons.close_rounded, size: 17, color: p.muted),
                    constraints: const BoxConstraints.tightFor(
                      width: 32,
                      height: 32,
                    ),
                    padding: EdgeInsets.zero,
                  ),
                ],
              ),
            ),
          ),
          if (expanded) ...[
            Divider(color: p.line, height: 1),
            Padding(
              padding: const EdgeInsets.all(14),
              child: FlowNodeConditionEditor(
                node: node,
                metadata: metadata,
                onChanged: onChanged,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _ClockButton extends StatelessWidget {
  const _ClockButton({
    required this.label,
    required this.value,
    required this.onTap,
  });

  final String label;
  final String value;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: p.surfaceHigh.withValues(alpha: 0.55),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(color: p.line),
      ),
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(label, style: LockinType.small(p)),
                    const SizedBox(height: 2),
                    Text(
                      value,
                      style: LockinType.body(p).copyWith(
                        fontSize: 15.5,
                        fontWeight: FontWeight.w700,
                        color: p.accent,
                      ),
                    ),
                  ],
                ),
              ),
              Icon(Icons.schedule_rounded, size: 17, color: p.muted),
            ],
          ),
        ),
      ),
    );
  }
}

class _AddPill extends StatelessWidget {
  const _AddPill({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: p.accent.withValues(alpha: 0.14),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: p.accent.withValues(alpha: 0.45)),
      ),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          child: Text(
            label,
            style: LockinType.small(p)
                .copyWith(color: p.accent, fontWeight: FontWeight.w700),
          ),
        ),
      ),
    );
  }
}
