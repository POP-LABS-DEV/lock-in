/// Compact tabular duration formatting helpers for charts and usage views.
String formatDurationMs(int ms) {
  if (ms <= 0) return '0m';
  final totalSeconds = ms ~/ 1000;
  if (totalSeconds < 60) return '<1m';
  final minutes = ms ~/ 60000;
  if (minutes < 60) return '${minutes}m';
  final hours = minutes ~/ 60;
  final rest = minutes % 60;
  if (rest == 0) return '${hours}h';
  return '${hours}h ${rest}m';
}

/// Short axis tick label for durations in minutes, e.g. `0m`, `45m`, `2h`, `2.5h`.
String formatAxisMinutes(double minutes) {
  final rounded = minutes.round();
  if (rounded <= 0) return '0m';
  if (rounded < 60) return '${rounded}m';
  if (rounded % 60 == 0) return '${rounded ~/ 60}h';
  final hours = rounded / 60.0;
  return '${hours.toStringAsFixed(1)}h';
}

/// Compact 12-hour clock label for hour index 0..23, e.g. `12a`, `9p`.
String formatShortHour(int hour) {
  final h = hour % 24;
  final twelve = h % 12 == 0 ? 12 : h % 12;
  return '$twelve${h >= 12 ? 'p' : 'a'}';
}

/// Readable 12-hour label for tooltips, e.g. `9:00 pm`.
String formatClockHour(int hour) {
  final h = hour % 24;
  final twelve = h % 12 == 0 ? 12 : h % 12;
  return '$twelve:00 ${h >= 12 ? 'pm' : 'am'}';
}

/// Whole percentage label for shares in `[0, 1]`.
String formatSharePercent(double share) {
  final clamped = share.clamp(0.0, 1.0);
  if (clamped > 0 && clamped < 0.01) return '<1%';
  return '${(clamped * 100).round()}%';
}
