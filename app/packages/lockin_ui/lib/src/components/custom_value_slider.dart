import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../colors.dart';
import '../pages/rules/v2/models/rule_flow_node.dart';
import '../type.dart';

/// Lock-In slider selector with rich preset stops AND an inline Custom numeric input.
///
/// Styled after the Protection screen's `ValuePicker` slider, replacing noisy chip walls.
class CustomValueSlider extends StatefulWidget {
  const CustomValueSlider({
    super.key,
    required this.values,
    required this.selected,
    required this.label,
    required this.onChanged,
    this.title,
    this.selectedLabel,
    this.showCustomBadge = true,
    this.unit = '',
    this.minCustom = 1,
    this.maxCustom = 1440,
    this.enabled = true,
  });

  final List<int> values;
  final int selected;
  final String Function(int value) label;
  final ValueChanged<int> onChanged;
  final String? title;
  final String? selectedLabel;
  final bool showCustomBadge;
  final String unit;
  final int minCustom;
  final int maxCustom;
  final bool enabled;

  @override
  State<CustomValueSlider> createState() => _CustomValueSliderState();
}

class _CustomValueSliderState extends State<CustomValueSlider> {
  bool _editingCustom = false;
  late final TextEditingController _ctrl;

  @override
  void initState() {
    super.initState();
    _ctrl = TextEditingController(text: '${widget.selected}');
  }

  @override
  void didUpdateWidget(covariant CustomValueSlider oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.selected != widget.selected && !_editingCustom) {
      _ctrl.text = '${widget.selected}';
    }
  }

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  int _nearestIndex(int value) {
    if (widget.values.isEmpty) return 0;
    var bestIdx = 0;
    var bestDist = (widget.values[0] - value).abs();
    for (var i = 1; i < widget.values.length; i++) {
      final d = (widget.values[i] - value).abs();
      if (d < bestDist) {
        bestDist = d;
        bestIdx = i;
      }
    }
    return bestIdx;
  }

  void _commitCustom() {
    final parsed = int.tryParse(_ctrl.text.trim());
    if (parsed != null) {
      final clamped = parsed.clamp(widget.minCustom, widget.maxCustom);
      widget.onChanged(clamped);
      _ctrl.text = '$clamped';
    } else {
      _ctrl.text = '${widget.selected}';
    }
    setState(() => _editingCustom = false);
  }

  @override
  Widget build(BuildContext context) {
    final values = widget.values;
    if (values.isEmpty) return const SizedBox.shrink();
    final p = LockinPalette.of(context);
    final enabled = widget.enabled;
    final idx = _nearestIndex(widget.selected);
    final isCustomValue = !values.contains(widget.selected);
    final tickIndices =
        values.length <= 5
              ? List<int>.generate(values.length, (i) => i)
              : <int>{
                  0,
                  ((values.length - 1) * 0.25).round(),
                  ((values.length - 1) * 0.5).round(),
                  ((values.length - 1) * 0.75).round(),
                  values.length - 1,
                }.toList()
          ..sort();

    return DecoratedBox(
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 10),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      if (widget.title != null)
                        Text(
                          widget.title!,
                          style: LockinType.small(p).copyWith(fontSize: 12),
                        ),
                      Row(
                        children: [
                          Flexible(
                            child: Text(
                              widget.selectedLabel ??
                                  widget.label(widget.selected),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.title(p).copyWith(
                                color: enabled ? p.accent : p.faint,
                                fontSize: 16,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                          if (isCustomValue && widget.showCustomBadge) ...[
                            const SizedBox(width: 6),
                            Text(
                              'Custom',
                              style: LockinType.small(p)
                                  .copyWith(fontSize: 11, color: p.muted),
                            ),
                          ],
                        ],
                      ),
                    ],
                  ),
                ),
                if (enabled)
                  Material(
                    color: _editingCustom
                        ? p.accent.withValues(alpha: 0.18)
                        : p.background.withValues(alpha: 0.75),
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                      side: BorderSide(
                        color: _editingCustom
                            ? p.accent.withValues(alpha: 0.6)
                            : p.line,
                      ),
                    ),
                    child: InkWell(
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                      onTap: () {
                        if (_editingCustom) {
                          _commitCustom();
                        } else {
                          _ctrl.text = '${widget.selected}';
                          setState(() => _editingCustom = true);
                        }
                      },
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 11,
                          vertical: 5,
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              _editingCustom
                                  ? Icons.check_rounded
                                  : Icons.edit_outlined,
                              size: 13,
                              color: _editingCustom ? p.accent : p.muted,
                            ),
                            const SizedBox(width: 4),
                            Text(
                              _editingCustom ? 'Apply' : 'Custom',
                              style: LockinType.small(p).copyWith(
                                fontSize: 12,
                                fontWeight: FontWeight.w600,
                                color: _editingCustom ? p.accent : p.text,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
              ],
            ),
            if (_editingCustom) ...[
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: TextField(
                      controller: _ctrl,
                      autofocus: true,
                      keyboardType: TextInputType.number,
                      inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                      style: LockinType.body(p)
                          .copyWith(fontWeight: FontWeight.w700),
                      onSubmitted: (_) => _commitCustom(),
                      decoration: InputDecoration(
                        hintText: '${widget.minCustom}–${widget.maxCustom}',
                        suffixText: widget.unit.isNotEmpty ? widget.unit : null,
                        suffixStyle: LockinType.small(p),
                        filled: true,
                        fillColor: p.background,
                        isDense: true,
                        contentPadding: const EdgeInsets.symmetric(
                          horizontal: 12,
                          vertical: 10,
                        ),
                        border: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(10),
                          borderSide: BorderSide(color: p.accent),
                        ),
                        enabledBorder: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(10),
                          borderSide: BorderSide(
                            color: p.accent.withValues(alpha: 0.6),
                          ),
                        ),
                        focusedBorder: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(10),
                          borderSide: BorderSide(color: p.accent, width: 1.4),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ],
            const SizedBox(height: 4),
            if (values.length > 1)
              SliderTheme(
                data: SliderTheme.of(context).copyWith(
                  activeTrackColor: enabled ? p.accent : p.faint,
                  inactiveTrackColor: p.line,
                  thumbColor: enabled ? p.accent : p.faint,
                  overlayColor: p.accent.withValues(alpha: 0.14),
                  trackHeight: 4,
                  thumbShape: const RoundSliderThumbShape(
                    enabledThumbRadius: 8,
                  ),
                ),
                child: Slider(
                  min: 0,
                  max: (values.length - 1).toDouble(),
                  divisions: values.length - 1,
                  value: idx.toDouble(),
                  onChanged: enabled
                      ? (raw) {
                          final next =
                              values[raw.round().clamp(0, values.length - 1)];
                          if (next != widget.selected) {
                            setState(() => _editingCustom = false);
                            widget.onChanged(next);
                          }
                        }
                      : null,
                ),
              ),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                for (var t = 0; t < tickIndices.length; t++)
                  Expanded(
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: enabled
                          ? () {
                              setState(() => _editingCustom = false);
                              widget.onChanged(values[tickIndices[t]]);
                            }
                          : null,
                      child: Align(
                        alignment: t == 0
                            ? Alignment.centerLeft
                            : t == tickIndices.length - 1
                            ? Alignment.centerRight
                            : Alignment.center,
                        child: Text(
                          widget.label(values[tickIndices[t]]),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.small(p).copyWith(
                            fontSize: 11.5,
                            color: values[tickIndices[t]] == widget.selected
                                ? (enabled ? p.accent : p.faint)
                                : p.muted,
                            fontWeight:
                                values[tickIndices[t]] == widget.selected
                                ? FontWeight.w700
                                : FontWeight.w400,
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Format minutes cleanly as `15m`, `1h`, `1h 30m`, or `24h`.
String formatMinutesShort(int minutes) {
  if (minutes < 60) return '${minutes}m';
  final h = minutes ~/ 60;
  final m = minutes % 60;
  if (m == 0) return '${h}h';
  return '${h}h ${m}m';
}

/// Slider-based Stay Blocked / Active Duration selector replacing duration chips.
class PunishmentDurationPicker extends StatelessWidget {
  const PunishmentDurationPicker({
    super.key,
    required this.duration,
    required this.onChanged,
    this.allowUntilCleared = false,
    this.allowDays = false,
  });

  final PunishmentDuration duration;
  final ValueChanged<PunishmentDuration> onChanged;
  final bool allowUntilCleared;
  final bool allowDays;

  static const _dayStops = <int>[1, 2, 3, 5, 7, 14];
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
    360,
    720,
    1440,
  ];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final modes = <(PunishmentDurationKind, String)>[
      (PunishmentDurationKind.whileTriggered, 'While active'),
      (PunishmentDurationKind.minutes, 'Set time'),
      (PunishmentDurationKind.restOfDay, 'Rest of day'),
      if (allowDays) (PunishmentDurationKind.days, 'Days'),
      if (allowUntilCleared)
        (PunishmentDurationKind.untilCleared, 'Until cleared'),
    ];
    final currentKind =
        (!allowDays && duration.kind == PunishmentDurationKind.days)
        ? PunishmentDurationKind.minutes
        : duration.kind;
    final minutesValue = duration.kind == PunishmentDurationKind.days
        ? (duration.value * 1440).clamp(5, 10080)
        : (duration.value > 0 ? duration.value : 15);
    final daysValue = duration.kind == PunishmentDurationKind.days
        ? duration.value.clamp(1, 30)
        : 1;

    PunishmentDuration durationFor(PunishmentDurationKind kind) =>
        switch (kind) {
          PunishmentDurationKind.whileTriggered =>
            const PunishmentDuration.whileTriggered(),
          PunishmentDurationKind.minutes => PunishmentDuration.minutes(
            minutesValue,
          ),
          PunishmentDurationKind.restOfDay =>
            const PunishmentDuration.restOfDay(),
          PunishmentDurationKind.untilCleared =>
            const PunishmentDuration.untilCleared(),
          PunishmentDurationKind.days => const PunishmentDuration.days(1),
        };

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (modes.length > 3)
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final m in modes)
                Material(
                  color: currentKind == m.$1 ? p.accent : p.background,
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    side: BorderSide(
                      color: currentKind == m.$1 ? p.accent : p.line,
                    ),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: InkWell(
                    onTap: () => onChanged(durationFor(m.$1)),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 7,
                      ),
                      child: Text(
                        m.$2,
                        style: LockinType.small(p).copyWith(
                          fontSize: 12,
                          fontWeight: FontWeight.w700,
                          color: currentKind == m.$1 ? p.onAccent : p.muted,
                        ),
                      ),
                    ),
                  ),
                ),
            ],
          )
        else
          Container(
            padding: const EdgeInsets.all(4),
            decoration: BoxDecoration(
              color: p.background,
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: Border.all(color: p.line),
            ),
            child: Row(
              children: [
                for (final m in modes)
                  Expanded(
                    child: GestureDetector(
                      onTap: () => onChanged(durationFor(m.$1)),
                      child: AnimatedContainer(
                        duration: const Duration(milliseconds: 160),
                        padding: const EdgeInsets.symmetric(
                          vertical: 8,
                          horizontal: 4,
                        ),
                        decoration: BoxDecoration(
                          color: currentKind == m.$1
                              ? p.accent
                              : Colors.transparent,
                          borderRadius: BorderRadius.circular(
                            LockinRadius.pill,
                          ),
                        ),
                        alignment: Alignment.center,
                        child: Text(
                          m.$2,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.small(p).copyWith(
                            fontSize: 12,
                            fontWeight: FontWeight.w700,
                            color: currentKind == m.$1 ? p.onAccent : p.muted,
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        if (currentKind == PunishmentDurationKind.minutes) ...[
          const SizedBox(height: 10),
          CustomValueSlider(
            title: 'Lockout duration',
            values: _minuteStops,
            selected: minutesValue,
            label: formatMinutesShort,
            unit: 'min',
            minCustom: 1,
            maxCustom: 10080,
            onChanged: (m) => onChanged(PunishmentDuration.minutes(m)),
          ),
        ],
        if (currentKind == PunishmentDurationKind.days) ...[
          const SizedBox(height: 10),
          CustomValueSlider(
            title: 'Lockout days',
            values: _dayStops,
            selected: daysValue,
            label: (d) => '$d ${d == 1 ? 'day' : 'days'}',
            unit: 'days',
            minCustom: 1,
            maxCustom: 30,
            onChanged: (d) => onChanged(PunishmentDuration.days(d)),
          ),
        ],
      ],
    );
  }
}
