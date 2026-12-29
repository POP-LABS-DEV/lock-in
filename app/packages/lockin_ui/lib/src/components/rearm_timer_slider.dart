import 'package:flutter/material.dart';

import '../colors.dart';
import '../type.dart';

/// Standard auto-rearm presets (minutes). `0` keeps the item off indefinitely.
const List<int> rearmTimerStops = <int>[
  0,
  15,
  30,
  60,
  120,
  240,
  480,
  720,
  1440,
];

/// Human-readable duration label for a rearm stop (`0` -> `Keep off`).
String formatRearmDuration(int minutes) {
  if (minutes <= 0) return 'Keep off';
  if (minutes < 60) return '${minutes}m';
  final hours = minutes ~/ 60;
  final rem = minutes % 60;
  if (rem == 0) return '${hours}h';
  return '${hours}h ${rem}m';
}

/// Clock preview (`4:30 pm` or `Tomorrow 9:00 am`) for an auto-rearm instant.
String formatRearmAtLabel(int minutes, {DateTime? now}) {
  if (minutes <= 0) return 'Stays off until you re-enable';
  final base = now ?? DateTime.now();
  final target = base.add(Duration(minutes: minutes));
  final hour12 = target.hour % 12 == 0 ? 12 : target.hour % 12;
  final min = target.minute.toString().padLeft(2, '0');
  final suffix = target.hour < 12 ? 'am' : 'pm';
  final nextDay =
      target.year != base.year ||
      target.month != base.month ||
      target.day != base.day;
  return nextDay
      ? 'Rearms tomorrow at $hour12:$min $suffix'
      : 'Rearms at $hour12:$min $suffix';
}

/// Horizontal slider picking when a toggled-off rule or shield should automatically rearm.
class RearmTimerSlider extends StatelessWidget {
  const RearmTimerSlider({
    super.key,
    required this.minutes,
    required this.onChanged,
    this.stops = rearmTimerStops,
    this.title = 'Auto-rearm timer',
    this.now,
    this.enabled = true,
  });

  final int minutes;
  final ValueChanged<int> onChanged;
  final List<int> stops;
  final String title;
  final DateTime? now;
  final bool enabled;

  int _closestIndex() {
    if (stops.isEmpty) return 0;
    final exact = stops.indexOf(minutes);
    if (exact >= 0) return exact;
    var bestIdx = 0;
    var bestDiff = (stops.first - minutes).abs();
    for (var i = 1; i < stops.length; i++) {
      final diff = (stops[i] - minutes).abs();
      if (diff < bestDiff) {
        bestDiff = diff;
        bestIdx = i;
      }
    }
    return bestIdx;
  }

  @override
  Widget build(BuildContext context) {
    if (stops.isEmpty) return const SizedBox.shrink();
    final palette = LockinPalette.of(context);
    final selectedIndex = _closestIndex();
    final selectedMinutes = stops[selectedIndex];
    final activeColor = selectedMinutes > 0 ? palette.accent : palette.muted;
    final ticks = {
      0,
      ((stops.length - 1) * 0.25).round(),
      ((stops.length - 1) * 0.5).round(),
      ((stops.length - 1) * 0.75).round(),
      stops.length - 1,
    }.toList()..sort();

    return Material(
      type: MaterialType.transparency,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: enabled ? palette.surface : palette.surfaceHigh,
          borderRadius: BorderRadius.circular(LockinRadius.card),
          border: Border.all(
            color: selectedMinutes > 0 && enabled
                ? palette.accent.withValues(alpha: 0.45)
                : palette.line,
          ),
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(
                    selectedMinutes > 0
                        ? Icons.timer_outlined
                        : Icons.pause_circle_outline_rounded,
                    size: 18,
                    color: enabled ? activeColor : palette.faint,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      title,
                      style: LockinType.small(palette).copyWith(
                        fontWeight: FontWeight.w600,
                        color: enabled ? palette.text : palette.faint,
                      ),
                    ),
                  ),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 10,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: selectedMinutes > 0
                          ? palette.accent.withValues(alpha: 0.14)
                          : palette.surfaceHigh,
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                    ),
                    child: Text(
                      formatRearmDuration(selectedMinutes),
                      style: LockinType.small(palette).copyWith(
                        fontWeight: FontWeight.w700,
                        color: enabled ? activeColor : palette.faint,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 4),
              Text(
                formatRearmAtLabel(selectedMinutes, now: now),
                style: LockinType.small(palette).copyWith(
                  color: selectedMinutes > 0 ? palette.muted : palette.faint,
                ),
              ),
              const SizedBox(height: 4),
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
                  max: (stops.length - 1).toDouble(),
                  divisions: stops.length - 1,
                  value: selectedIndex.toDouble(),
                  onChanged: enabled
                      ? (raw) {
                          final idx = raw.round().clamp(0, stops.length - 1);
                          if (stops[idx] != selectedMinutes) {
                            onChanged(stops[idx]);
                          }
                        }
                      : null,
                ),
              ),
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  for (var t = 0; t < ticks.length; t++)
                    Expanded(
                      child: GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: enabled
                            ? () => onChanged(stops[ticks[t]])
                            : null,
                        child: Align(
                          alignment: t == 0
                              ? Alignment.centerLeft
                              : t == ticks.length - 1
                              ? Alignment.centerRight
                              : Alignment.center,
                          child: Text(
                            stops[ticks[t]] == 0
                                ? 'Off'
                                : formatRearmDuration(stops[ticks[t]]),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.small(palette).copyWith(
                              fontSize: 12,
                              color: stops[ticks[t]] == selectedMinutes
                                  ? (enabled ? palette.accent : palette.faint)
                                  : (enabled ? palette.muted : palette.faint),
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
