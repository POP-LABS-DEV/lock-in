import 'package:flutter/material.dart';

/// Hour and minute picker. Returns minutes from midnight, or null if dismissed.
///
/// Alarm editors can call this later. It does not write a flow.
Future<int?> pickMinuteOfDay(BuildContext context, int minute) async {
  final day = minute % 1440;
  final wrapped = day < 0 ? day + 1440 : day;
  final picked = await showTimePicker(
    context: context,
    initialTime: TimeOfDay(hour: wrapped ~/ 60, minute: wrapped % 60),
  );
  if (picked == null) return null;
  return picked.hour * 60 + picked.minute;
}
