import 'package:flutter/material.dart';

/// The one clock for every time in the app: lights out, wake, usage resets,
/// wind down. Returns minutes from midnight, or null when it is dismissed.
Future<int?> pickClock(BuildContext context, int minute) async {
  var value = minute % 1440;
  if (value < 0) value += 1440;
  final picked = await showTimePicker(
    context: context,
    initialTime: TimeOfDay(hour: value ~/ 60, minute: value % 60),
    initialEntryMode: TimePickerEntryMode.dial,
    builder: (context, child) => MediaQuery(
      data: MediaQuery.of(context).copyWith(alwaysUse24HourFormat: false),
      child: child ?? const SizedBox.shrink(),
    ),
  );
  if (picked == null) return null;
  return picked.hour * 60 + picked.minute;
}
