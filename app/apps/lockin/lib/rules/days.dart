import 'package:lockin_proto/lockin_proto.dart';

Set<int> dayIndexes(Iterable<DayOfWeek> days) {
  return {
    for (final day in days)
      if (day.value >= 1 && day.value <= 7) day.value - 1,
  };
}

List<DayOfWeek> dayValues(Set<int> days) {
  final ordered = days.toList()..sort();
  return [for (final index in ordered) ?DayOfWeek.valueOf(index + 1)];
}

String daySpan(Set<int> days) {
  const names = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  if (days.length == 7) return 'Every day';
  if (days.length == 5 && days.containsAll({0, 1, 2, 3, 4})) {
    return 'Mon to Fri';
  }
  if (days.length == 2 && days.containsAll({5, 6})) return 'Sat and Sun';
  final ordered = days.toList()..sort();
  if (ordered.isEmpty) return 'No days';
  return ordered.map((day) => names[day]).join(', ');
}
