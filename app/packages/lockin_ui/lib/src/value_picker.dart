import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

/// A horizontal slider control for selecting a value from a discrete list.
class ValuePicker<T> extends StatelessWidget {
  const ValuePicker({
    super.key,
    required this.values,
    required this.selected,
    required this.label,
    this.onChanged,
  });

  final List<T> values;
  final T selected;
  final String Function(T value) label;
  final ValueChanged<T>? onChanged;

  @override
  Widget build(BuildContext context) {
    if (values.isEmpty) {
      return const SizedBox.shrink();
    }
    final palette = LockinPalette.of(context);
    final enabled = onChanged != null;
    final selectedIndex = values.indexOf(selected).clamp(0, values.length - 1);
    final tickIndices =
        values.length <= 6
              ? List<int>.generate(values.length, (i) => i)
              : <int>{
                  0,
                  ((values.length - 1) * 0.25).round(),
                  ((values.length - 1) * 0.5).round(),
                  ((values.length - 1) * 0.75).round(),
                  values.length - 1,
                }.toList()
          ..sort();

    return Material(
      type: MaterialType.transparency,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: enabled ? palette.surface : palette.surfaceHigh,
          borderRadius: BorderRadius.circular(LockinRadius.card),
          border: Border.all(color: palette.line),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(
                    label(values[selectedIndex]),
                    style: LockinType.title(palette).copyWith(
                      color: enabled ? palette.accent : palette.faint,
                      fontSize: 15,
                    ),
                  ),
                  Text(
                    '${label(values.first)} – ${label(values.last)}',
                    style: LockinType.small(
                      palette,
                    ).copyWith(color: enabled ? palette.muted : palette.faint),
                  ),
                ],
              ),
              const SizedBox(height: 4),
              if (values.length > 1)
                SliderTheme(
                  data: SliderTheme.of(context).copyWith(
                    activeTrackColor: enabled ? palette.accent : palette.faint,
                    inactiveTrackColor: palette.line,
                    thumbColor: enabled ? palette.accent : palette.faint,
                    overlayColor: palette.accent.withValues(alpha: 0.12),
                    trackHeight: 4,
                  ),
                  child: Slider(
                    min: 0,
                    max: (values.length - 1).toDouble(),
                    divisions: values.length - 1,
                    value: selectedIndex.toDouble(),
                    onChanged: enabled
                        ? (raw) {
                            final idx = raw.round().clamp(0, values.length - 1);
                            if (values[idx] != selected) {
                              onChanged!(values[idx]);
                            }
                          }
                        : null,
                  ),
                )
              else
                const SizedBox(height: 24),
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  for (var t = 0; t < tickIndices.length; t++)
                    Expanded(
                      child: GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: enabled
                            ? () => onChanged!(values[tickIndices[t]])
                            : null,
                        child: Align(
                          alignment: t == 0
                              ? Alignment.centerLeft
                              : t == tickIndices.length - 1
                              ? Alignment.centerRight
                              : Alignment.center,
                          child: Text(
                            label(values[tickIndices[t]]),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.small(palette).copyWith(
                              color: values[tickIndices[t]] == selected
                                  ? (enabled ? palette.accent : palette.faint)
                                  : (enabled ? palette.muted : palette.faint),
                              fontSize: 12,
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
      ),
    );
  }
}
