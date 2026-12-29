import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';

/// One row of equal choices. Nothing wraps onto a second line.
class ChoiceRow<T> extends StatelessWidget {
  const ChoiceRow({
    super.key,
    required this.labels,
    required this.values,
    required this.selected,
    required this.onSelected,
  });

  final List<String> labels;
  final List<T> values;
  final T selected;
  final ValueChanged<T> onSelected;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        for (var i = 0; i < values.length; i++) ...[
          if (i > 0) const SizedBox(width: 8),
          Expanded(
            child: _Choice(
              label: labels[i],
              on: values[i] == selected,
              palette: palette,
              onTap: () => onSelected(values[i]),
            ),
          ),
        ],
      ],
    );
  }
}

class _Choice extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.on,
    required this.palette,
    required this.onTap,
  });

  final String label;
  final bool on;
  final LockinPalette palette;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final foreground = on ? palette.onAccent : palette.text;
    return Material(
      color: on ? palette.accent : palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: on ? BorderSide.none : BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: SizedBox(
          height: 40,
          child: Center(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              child: FittedBox(
                fit: BoxFit.scaleDown,
                child: Text(
                  label,
                  maxLines: 1,
                  style: LockinType.body(palette).copyWith(
                    color: foreground,
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
