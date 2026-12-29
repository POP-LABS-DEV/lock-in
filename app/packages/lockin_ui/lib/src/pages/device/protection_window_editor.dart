import 'package:flutter/material.dart';

import '../../weekday_strip.dart';
import '../rules/choice_row.dart';
import '../rules/minute_label.dart';

/// Days and hours for one weekly unlock window.
class ProtectionWindowEditor extends StatelessWidget {
  const ProtectionWindowEditor({
    super.key,
    required this.start,
    required this.end,
    required this.days,
    this.onStart,
    this.onEnd,
    this.onDay,
  });

  final int start;
  final int end;
  final Set<int> days;
  final ValueChanged<int>? onStart;
  final ValueChanged<int>? onEnd;
  final ValueChanged<int>? onDay;

  static const starts = <int>[6 * 60, 9 * 60, 18 * 60, 21 * 60];
  static const ends = <int>[7 * 60, 12 * 60, 17 * 60, 22 * 60];

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        WeekdayStrip(selected: days, onToggle: onDay),
        const SizedBox(height: 10),
        ChoiceRow<int>(
          labels: [for (final minute in starts) shortMinute(minute)],
          values: starts,
          selected: starts.contains(start) ? start : starts[1],
          onSelected: onStart ?? (_) {},
        ),
        const SizedBox(height: 8),
        ChoiceRow<int>(
          labels: [for (final minute in ends) shortMinute(minute)],
          values: ends,
          selected: ends.contains(end) ? end : ends[2],
          onSelected: onEnd ?? (_) {},
        ),
      ],
    );
  }
}
