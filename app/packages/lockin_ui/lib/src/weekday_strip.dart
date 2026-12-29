import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class WeekdayStrip extends StatelessWidget {
  const WeekdayStrip({super.key, required this.selected, this.onToggle});

  final Set<int> selected;
  final ValueChanged<int>? onToggle;

  static const labels = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        for (var day = 0; day < labels.length; day++) ...[
          if (day > 0) const SizedBox(width: 6),
          Expanded(
            child: _Day(
              label: labels[day],
              on: selected.contains(day),
              palette: palette,
              onTap: onToggle == null ? null : () => onToggle!(day),
            ),
          ),
        ],
      ],
    );
  }
}

class _Day extends StatelessWidget {
  const _Day({
    required this.label,
    required this.on,
    required this.palette,
    this.onTap,
  });

  final String label;
  final bool on;
  final LockinPalette palette;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    return Material(
      color: on ? palette.tint(palette.accent, 0.16) : palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(
          color: on ? palette.accent.withValues(alpha: 0.35) : palette.line,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: SizedBox(
          height: 44,
          child: Center(
            child: Text(
              label,
              style: LockinType.title(palette).copyWith(
                color: on ? palette.accent : palette.faint,
                fontSize: 15,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
