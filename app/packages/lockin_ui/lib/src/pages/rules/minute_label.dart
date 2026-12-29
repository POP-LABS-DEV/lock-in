/// Wall-clock label for a minute of the local day, such as `9:00 pm`.
String minuteLabel(int minute) {
  var value = minute % 1440;
  if (value < 0) value += 1440;
  final hour24 = value ~/ 60;
  final mins = value % 60;
  final suffix = hour24 >= 12 ? 'pm' : 'am';
  final hour12 = hour24 % 12 == 0 ? 12 : hour24 % 12;
  final mm = mins.toString().padLeft(2, '0');
  return '$hour12:$mm $suffix';
}

/// Shorter chip label, such as `9 pm` or `9:30 pm`.
String shortMinute(int minute) {
  var value = minute % 1440;
  if (value < 0) value += 1440;
  final hour24 = value ~/ 60;
  final mins = value % 60;
  final suffix = hour24 >= 12 ? 'pm' : 'am';
  final hour12 = hour24 % 12 == 0 ? 12 : hour24 % 12;
  if (mins == 0) return '$hour12 $suffix';
  final mm = mins.toString().padLeft(2, '0');
  return '$hour12:$mm $suffix';
}
