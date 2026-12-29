/// Clock label such as `1:15 PM`. Uses the wall time already on [time].
String calendarClock(DateTime time) {
  final hour24 = time.hour;
  final suffix = hour24 >= 12 ? 'PM' : 'AM';
  final hour12 = hour24 % 12 == 0 ? 12 : hour24 % 12;
  final mm = time.minute.toString().padLeft(2, '0');
  return '$hour12:$mm $suffix';
}

/// Length such as `45m`, `1h`, or `1h 30m`.
String calendarLength(int minutes) {
  if (minutes <= 0) return '0m';
  final hours = minutes ~/ 60;
  final rest = minutes % 60;
  if (hours == 0) return '${rest}m';
  if (rest == 0) return '${hours}h';
  return '${hours}h ${rest}m';
}

/// `1:15 PM to 2:45 PM (1h 30m)`.
String calendarSpanLabel(DateTime start, DateTime end) {
  final minutes = end.difference(start).inMinutes;
  return '${calendarClock(start)} to ${calendarClock(end)} (${calendarLength(minutes)})';
}
