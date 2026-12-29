import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../components/custom_value_slider.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_switch.dart';
import '../../../../notice_banner.dart';
import '../../../../type.dart';
import '../../target_icon.dart';
import '../../target_icons.dart';
import '../models/basic_rule_model.dart';

/// Next quota values after a control change. Invalid pairs are already cleared.
class QuotaScopeNext {
  const QuotaScopeNext({
    required this.metric,
    required this.limitMinutes,
    required this.window,
    required this.rollingMinutes,
    required this.perApp,
    required this.countMedia,
    required this.counted,
  });

  final String metric;
  final int limitMinutes;
  final String window;
  final int rollingMinutes;
  final bool perApp;
  final bool countMedia;
  final List<BasicTargetItem> counted;
}

/// Day, hour, and rolling length, plus the combined or per-app budget.
///
/// A goal also picks the apps whose time finishes it.
class QuotaScopeSection extends StatelessWidget {
  const QuotaScopeSection({
    super.key,
    required this.goal,
    required this.metric,
    required this.limitMinutes,
    required this.window,
    required this.rollingMinutes,
    required this.perApp,
    required this.countMedia,
    required this.counted,
    required this.blocked,
    required this.everythingMode,
    required this.onChanged,
    this.onPickCounted,
    this.showCountMediaToggle = false,
  });

  final bool goal;
  final String metric;
  final int limitMinutes;
  final String window;
  final int rollingMinutes;
  final bool perApp;
  final bool countMedia;
  final List<BasicTargetItem> counted;
  final List<BasicTargetItem> blocked;
  final bool everythingMode;
  final ValueChanged<QuotaScopeNext> onChanged;
  final Future<List<BasicTargetItem>?> Function(List<BasicTargetItem> current)?
  onPickCounted;
  final bool showCountMediaToggle;

  static const _minuteStops = <int>[
    5,
    10,
    15,
    20,
    30,
    45,
    60,
    90,
    120,
    180,
    240,
  ];
  static const _openStops = <int>[1, 2, 3, 5, 8, 10, 15, 20, 30, 50];
  static const _rollingStops = <int>[15, 30, 45, 60, 90, 120, 180, 240, 360];

  void _emit({
    String? metric,
    int? limitMinutes,
    String? window,
    int? rollingMinutes,
    bool? perApp,
    bool? countMedia,
    List<BasicTargetItem>? counted,
  }) {
    final nextMetric = goal ? 'minutes' : (metric ?? this.metric);
    final minutes = nextMetric != 'opens';
    final nextWindow = window ?? this.window;
    final day = nextWindow != 'hour' && nextWindow != 'rolling';
    final media = (countMedia ?? this.countMedia) && minutes;
    final rolling =
        ((rollingMinutes ?? this.rollingMinutes) / 15).round().clamp(1, 24) *
        15;
    onChanged(
      QuotaScopeNext(
        metric: nextMetric,
        limitMinutes: (limitMinutes ?? this.limitMinutes).clamp(
          1,
          minutes ? 1440 : 500,
        ),
        window: day ? 'day' : nextWindow,
        rollingMinutes: rolling,
        perApp: (perApp ?? this.perApp) && day && !media,
        countMedia: media,
        counted: counted ?? this.counted,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final opens = !goal && metric == 'opens';
    final day = window != 'hour' && window != 'rolling';
    final notice = goal
        ? goalCountNotice(
            counted: counted,
            blocked: blocked,
            everythingMode: everythingMode,
          )
        : null;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (!goal) ...[
          _ChoiceRow(
            options: const [('minutes', 'Time used'), ('opens', 'App opens')],
            selected: opens ? 'opens' : 'minutes',
            onSelect: (value) => _emit(
              metric: value,
              limitMinutes: value == 'opens'
                  ? limitMinutes.clamp(1, 50)
                  : limitMinutes.clamp(5, 720),
              countMedia: value == 'opens' ? false : countMedia,
            ),
          ),
          const SizedBox(height: 12),
        ],
        CustomValueSlider(
          title: goal
              ? 'Time to reach'
              : (opens ? 'Daily opens allowance' : 'Time allowance'),
          values: opens ? _openStops : _minuteStops,
          selected: limitMinutes,
          label: (v) =>
              opens ? '$v ${v == 1 ? 'open' : 'opens'}' : formatMinutesShort(v),
          unit: opens ? 'opens' : 'min',
          minCustom: 1,
          maxCustom: opens ? 500 : 1440,
          onChanged: (v) => _emit(limitMinutes: v),
        ),
        const SizedBox(height: 12),
        _ChoiceRow(
          options: const [
            ('day', 'Day'),
            ('hour', 'Hour'),
            ('rolling', 'Rolling'),
          ],
          selected: day ? 'day' : window,
          onSelect: (value) => _emit(window: value),
        ),
        if (window == 'rolling') ...[
          const SizedBox(height: 12),
          CustomValueSlider(
            title: 'Rolling window',
            values: _rollingStops,
            selected: rollingMinutes.clamp(15, 360),
            label: formatMinutesShort,
            unit: 'min',
            minCustom: 15,
            maxCustom: 360,
            onChanged: (v) => _emit(rollingMinutes: v),
          ),
        ],
        if (day && !countMedia) ...[
          const SizedBox(height: 12),
          _ChoiceRow(
            options: const [('combined', 'Combined'), ('each', 'Per app')],
            selected: perApp ? 'each' : 'combined',
            onSelect: (value) => _emit(perApp: value == 'each'),
          ),
        ],
        if (showCountMediaToggle) ...[
          const SizedBox(height: 12),
          _MediaToggle(
            value: countMedia && !opens,
            enabled: !opens,
            onChanged: (value) => _emit(countMedia: value),
          ),
        ],
        if (goal) ...[
          const SizedBox(height: 14),
          if (onPickCounted != null)
            LockinButton(
              label: counted.isEmpty
                  ? 'Apps to count'
                  : 'Apps to count (${counted.length})',
              kind: LockinButtonKind.secondary,
              onPressed: () async {
                final picked = await onPickCounted!(counted);
                if (picked != null) _emit(counted: picked);
              },
            ),
          if (counted.isNotEmpty) ...[
            const SizedBox(height: 10),
            for (final target in counted) ...[
              _CountedRow(
                target: target,
                onRemove: () => _emit(
                  counted: [
                    for (final item in counted)
                      if (item.id != target.id) item,
                  ],
                ),
              ),
              const SizedBox(height: 8),
            ],
          ],
          if (notice != null) ...[
            const SizedBox(height: 4),
            NoticeBanner(message: notice, tone: NoticeTone.warning),
          ],
        ],
      ],
    );
  }
}

/// Warns when a goal counts an app the rule also blocks.
String? goalCountNotice({
  required List<BasicTargetItem> counted,
  required List<BasicTargetItem> blocked,
  required bool everythingMode,
}) {
  if (counted.isEmpty) {
    return everythingMode
        ? 'Pick the apps whose time finishes this goal. Until then, the rule counts every app it blocks.'
        : 'Pick the apps whose time finishes this goal. Until then, the rule counts its own targets.';
  }
  String nameOf(BasicTargetItem target) =>
      target.label.isEmpty ? target.id : target.label;
  if (everythingMode) {
    final names = [for (final target in counted) nameOf(target)];
    return 'Every App includes ${_joinNames(names)}, so this goal can never finish while ${_stay(names.length)} blocked.';
  }
  final blockedIds = {for (final target in blocked) target.id};
  final blockedLabels = {for (final target in blocked) target.label};
  final shared = [
    for (final target in counted)
      if (blockedIds.contains(target.id) ||
          (target.label.isNotEmpty && blockedLabels.contains(target.label)))
        nameOf(target),
  ];
  if (shared.isEmpty) return null;
  return '${_joinNames(shared)} ${_be(shared.length)} in both lists, so this goal can never finish while ${_stay(shared.length)} blocked.';
}

String _joinNames(List<String> names) {
  if (names.length <= 1) return names.isEmpty ? 'the apps' : names.single;
  if (names.length == 2) return '${names[0]} and ${names[1]}';
  return '${names.sublist(0, names.length - 1).join(', ')}, and ${names.last}';
}

String _be(int count) => count == 1 ? 'is' : 'are';

String _stay(int count) => count == 1 ? 'that app stays' : 'those apps stay';

class _ChoiceRow extends StatelessWidget {
  const _ChoiceRow({
    required this.options,
    required this.selected,
    required this.onSelect,
  });

  final List<(String, String)> options;
  final String selected;
  final ValueChanged<String> onSelect;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: p.background,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          for (final option in options)
            Expanded(
              child: GestureDetector(
                onTap: () => onSelect(option.$1),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 160),
                  padding: const EdgeInsets.symmetric(vertical: 7),
                  decoration: BoxDecoration(
                    color: selected == option.$1
                        ? p.surfaceHigh
                        : Colors.transparent,
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                  ),
                  alignment: Alignment.center,
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    child: Text(
                      option.$2,
                      maxLines: 1,
                      style: LockinType.small(p).copyWith(
                        fontWeight: FontWeight.w700,
                        color: selected == option.$1 ? p.text : p.muted,
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _CountedRow extends StatelessWidget {
  const _CountedRow({required this.target, required this.onRemove});

  final BasicTargetItem target;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final label = target.label.isEmpty ? target.id : target.label;
    return Container(
      padding: const EdgeInsets.fromLTRB(10, 8, 6, 8),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          TargetIcon(
            name: label,
            image: target.suspectedNsfw ? null : target.iconBytes,
            icon: targetIconFor(
              kind: target.kind,
              id: target.id,
              title: label,
              extensionId: target.extensionId ?? '',
              suspectedNsfw: target.suspectedNsfw,
            ),
            tone: targetToneFor(
              kind: target.kind,
              id: target.id,
              title: label,
              extensionId: target.extensionId ?? '',
              suspectedNsfw: target.suspectedNsfw,
            ),
            size: 24,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: LockinType.body(p).copyWith(fontWeight: FontWeight.w700),
            ),
          ),
          IconButton(
            onPressed: onRemove,
            icon: Icon(Icons.close_rounded, size: 17, color: p.muted),
            constraints: const BoxConstraints.tightFor(width: 32, height: 32),
            padding: EdgeInsets.zero,
          ),
        ],
      ),
    );
  }
}

class _MediaToggle extends StatelessWidget {
  const _MediaToggle({
    required this.value,
    required this.enabled,
    required this.onChanged,
  });

  final bool value;
  final bool enabled;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Opacity(
      opacity: enabled ? 1 : 0.45,
      child: Container(
        padding: const EdgeInsets.fromLTRB(14, 8, 8, 8),
        decoration: BoxDecoration(
          color: p.surfaceHigh.withValues(alpha: 0.45),
          borderRadius: BorderRadius.circular(14),
          border: Border.all(color: p.line),
        ),
        child: Row(
          children: [
            Icon(Icons.headphones_outlined, size: 18, color: p.accent),
            const SizedBox(width: 10),
            Expanded(
              child: Text(
                'Count background usage',
                style: LockinType.small(p)
                    .copyWith(color: p.text, fontWeight: FontWeight.w600),
              ),
            ),
            LockinSwitch(value: value, onChanged: enabled ? onChanged : null),
          ],
        ),
      ),
    );
  }
}
