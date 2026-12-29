import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'type.dart';

class TimeSpan extends StatelessWidget {
  const TimeSpan({
    super.key,
    required this.startLabel,
    required this.start,
    required this.startHint,
    required this.endLabel,
    required this.end,
    required this.endHint,
    this.onStart,
    this.onEnd,
  });

  final String startLabel;
  final String start;
  final String startHint;
  final String endLabel;
  final String end;
  final String endHint;
  final VoidCallback? onStart;
  final VoidCallback? onEnd;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(
          child: _TimeCell(
            label: startLabel,
            time: start,
            hint: startHint,
            onTap: onStart,
          ),
        ),
        const SizedBox(width: LockinSpace.sm),
        Expanded(
          child: _TimeCell(
            label: endLabel,
            time: end,
            hint: endHint,
            onTap: onEnd,
          ),
        ),
      ],
    );
  }
}

class _TimeCell extends StatelessWidget {
  const _TimeCell({
    required this.label,
    required this.time,
    required this.hint,
    this.onTap,
  });

  final String label;
  final String time;
  final String hint;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label.toUpperCase(), style: LockinType.caption(palette)),
          const SizedBox(height: 10),
          Text(time, style: LockinType.numeral(palette)),
          const SizedBox(height: 4),
          Text(hint, style: LockinType.small(palette)),
        ],
      ),
    );
  }
}
