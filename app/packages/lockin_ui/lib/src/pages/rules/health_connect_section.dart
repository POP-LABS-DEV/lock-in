import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../lockin_text_field.dart';
import '../../type.dart';
import 'editor/editor_card.dart';

const healthConnectExtensionId = 'lock-in.extension.health_connect';

const healthWindowDays = <int>[1, 3, 7, 14, 30];

/// One calorie range. A missing bound is not checked.
class CalorieRangeCheck {
  const CalorieRangeCheck({
    required this.metric,
    required this.windowDays,
    this.minKcal,
    this.maxKcal,
  });

  /// `nutrition`, `active`, or `total`.
  final String metric;
  final int windowDays;
  final int? minKcal;
  final int? maxKcal;

  String get signalId => '${metric}_kcal_${windowDays}d';
}

/// Calorie ranges and a workout gap from Health Connect.
class HealthConnectSection extends StatelessWidget {
  const HealthConnectSection({
    super.key,
    required this.checks,
    required this.maxDaysSinceWorkout,
    required this.failClosed,
    required this.onChecksChanged,
    required this.onMaxDaysChanged,
    required this.onFailClosedChanged,
    this.onRequestAccess,
    this.editable = true,
    this.collapsible = false,
  });

  final List<CalorieRangeCheck> checks;
  final int? maxDaysSinceWorkout;
  final bool failClosed;
  final bool editable;
  final bool collapsible;
  final ValueChanged<List<CalorieRangeCheck>> onChecksChanged;
  final ValueChanged<int?> onMaxDaysChanged;
  final ValueChanged<bool> onFailClosedChanged;
  final VoidCallback? onRequestAccess;

  void _replace(int index, CalorieRangeCheck next) {
    final copy = [...checks];
    copy[index] = next;
    onChecksChanged(copy);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final days = maxDaysSinceWorkout;
    final active = checks.isNotEmpty || days != null;
    final parts = <String>[
      if (checks.isNotEmpty)
        '${checks.length} range${checks.length == 1 ? '' : 's'}',
      if (days != null) 'Workout ${days}d',
    ];
    return EditorCard(
      title: 'Health Connect',
      trailing: active ? parts.join(' · ') : 'Off',
      collapsible: collapsible,
      initiallyExpanded: !collapsible || active,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Block when calories leave a range or a workout is overdue.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 10),
          for (var i = 0; i < checks.length; i++) ...[
            _CheckRow(
              check: checks[i],
              editable: editable,
              onChanged: (next) => _replace(i, next),
              onRemove: () {
                final copy = [...checks]..removeAt(i);
                onChecksChanged(copy);
              },
            ),
            const SizedBox(height: 8),
          ],
          if (editable)
            LockinButton(
              label: 'Add calorie range',
              kind: LockinButtonKind.secondary,
              icon: Icons.add,
              onPressed: () => onChecksChanged([
                ...checks,
                const CalorieRangeCheck(
                  metric: 'nutrition',
                  windowDays: 1,
                  maxKcal: 2000,
                ),
              ]),
            ),
          const SizedBox(height: 12),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.fitness_center_outlined,
                tone: days != null ? LockinTone.accent : LockinTone.neutral,
                title: 'Block if a workout is overdue',
                subtitle: days == null
                    ? 'Off'
                    : 'No workout in $days ${days == 1 ? 'day' : 'days'}',
                trailing: LockinSwitch(
                  value: days != null,
                  onChanged: editable
                      ? (value) => onMaxDaysChanged(value ? (days ?? 3) : null)
                      : null,
                ),
              ),
              if (days != null)
                Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 16,
                    vertical: 4,
                  ),
                  child: Row(
                    children: [
                      const Expanded(child: Text('Days')),
                      IconButton(
                        tooltip: 'Fewer days',
                        onPressed: editable && days > 1
                            ? () => onMaxDaysChanged(days - 1)
                            : null,
                        icon: const Icon(Icons.remove_circle_outline),
                      ),
                      Text('$days'),
                      IconButton(
                        tooltip: 'More days',
                        onPressed: editable && days < 30
                            ? () => onMaxDaysChanged(days + 1)
                            : null,
                        icon: const Icon(Icons.add_circle_outline),
                      ),
                    ],
                  ),
                ),
              GroupRow(
                icon: Icons.lock_outline,
                tone: failClosed ? LockinTone.accent : LockinTone.neutral,
                title: 'Block if Health Connect is unavailable',
                subtitle: 'Block when calories and workouts cannot be read',
                trailing: LockinSwitch(
                  value: failClosed,
                  onChanged: editable ? onFailClosedChanged : null,
                ),
              ),
            ],
          ),
          if (onRequestAccess != null) ...[
            const SizedBox(height: 12),
            LockinButton(
              label: 'Allow Health Connect',
              kind: LockinButtonKind.quiet,
              onPressed: editable ? onRequestAccess : null,
            ),
          ],
        ],
      ),
    );
  }
}

class _CheckRow extends StatefulWidget {
  const _CheckRow({
    required this.check,
    required this.editable,
    required this.onChanged,
    required this.onRemove,
  });

  final CalorieRangeCheck check;
  final bool editable;
  final ValueChanged<CalorieRangeCheck> onChanged;
  final VoidCallback onRemove;

  @override
  State<_CheckRow> createState() => _CheckRowState();
}

class _CheckRowState extends State<_CheckRow> {
  late final TextEditingController _min = TextEditingController(
    text: _text(widget.check.minKcal),
  );
  late final TextEditingController _max = TextEditingController(
    text: _text(widget.check.maxKcal),
  );

  @override
  void didUpdateWidget(covariant _CheckRow oldWidget) {
    super.didUpdateWidget(oldWidget);
    _sync(_min, widget.check.minKcal);
    _sync(_max, widget.check.maxKcal);
  }

  @override
  void dispose() {
    _min.dispose();
    _max.dispose();
    super.dispose();
  }

  void _sync(TextEditingController controller, int? value) {
    final text = _text(value);
    if (controller.text != text) controller.text = text;
  }

  void _emit({String? metric, int? windowDays}) {
    widget.onChanged(
      CalorieRangeCheck(
        metric: metric ?? widget.check.metric,
        windowDays: windowDays ?? widget.check.windowDays,
        minKcal: int.tryParse(_min.text.trim()),
        maxKcal: int.tryParse(_max.text.trim()),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final check = widget.check;
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border.all(color: palette.line),
        borderRadius: BorderRadius.circular(12),
      ),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 8, 4, 8),
        child: Column(
          children: [
            Row(
              children: [
                Expanded(
                  child: DropdownButton<String>(
                    isExpanded: true,
                    value: check.metric,
                    underline: const SizedBox.shrink(),
                    onChanged: widget.editable
                        ? (value) {
                            if (value != null) _emit(metric: value);
                          }
                        : null,
                    items: const [
                      DropdownMenuItem(
                        value: 'nutrition',
                        child: Text('Eaten'),
                      ),
                      DropdownMenuItem(value: 'active', child: Text('Active')),
                      DropdownMenuItem(value: 'total', child: Text('Total')),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                DropdownButton<int>(
                  value: healthWindowDays.contains(check.windowDays)
                      ? check.windowDays
                      : 1,
                  underline: const SizedBox.shrink(),
                  onChanged: widget.editable
                      ? (value) {
                          if (value != null) _emit(windowDays: value);
                        }
                      : null,
                  items: [
                    for (final days in healthWindowDays)
                      DropdownMenuItem(value: days, child: Text('${days}d')),
                  ],
                ),
                IconButton(
                  tooltip: 'Remove range',
                  onPressed: widget.editable ? widget.onRemove : null,
                  icon: const Icon(Icons.close),
                ),
              ],
            ),
            Row(
              children: [
                Expanded(
                  child: LockinTextField(
                    controller: _min,
                    hint: 'Min kcal',
                    label: 'Min',
                    minLines: 1,
                    maxLines: 1,
                    keyboardType: TextInputType.number,
                    onChanged: widget.editable ? (_) => _emit() : null,
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: LockinTextField(
                    controller: _max,
                    hint: 'Max kcal',
                    label: 'Max',
                    minLines: 1,
                    maxLines: 1,
                    keyboardType: TextInputType.number,
                    onChanged: widget.editable ? (_) => _emit() : null,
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

String _text(int? value) => value == null ? '' : '$value';
