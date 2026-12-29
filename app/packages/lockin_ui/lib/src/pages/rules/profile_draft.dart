const _monthLabels = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

/// One local calendar day, or an inclusive range, when a profile stays off.
class ProfileDateOff {
  const ProfileDateOff({required this.start, this.end});

  final DateTime start;
  final DateTime? end;

  bool get isSingleDay {
    final last = end;
    if (last == null) return true;
    return _sameDay(start, last);
  }

  /// `Dec 25, 2026` or `Dec 24 – Dec 26, 2026`.
  String get label {
    if (isSingleDay) return formatProfileDate(start);
    final endDate = end!;
    final startLabel = start.year == endDate.year
        ? '${_monthLabels[start.month - 1]} ${start.day}'
        : formatProfileDate(start);
    return '$startLabel – ${formatProfileDate(endDate)}';
  }

  @override
  bool operator ==(Object other) {
    if (other is! ProfileDateOff) return false;
    if (!_sameDay(start, other.start)) return false;
    final single = isSingleDay;
    if (single != other.isSingleDay) return false;
    if (single) return true;
    return _sameDay(end!, other.end!);
  }

  @override
  int get hashCode {
    final startHash = Object.hash(start.year, start.month, start.day);
    if (isSingleDay) return Object.hash(startHash, 0);
    return Object.hash(startHash, end!.year, end!.month, end!.day);
  }
}

String formatProfileDate(DateTime date) =>
    '${_monthLabels[date.month - 1]} ${date.day}, ${date.year}';

DateTime profileDateOnly(DateTime value) =>
    DateTime(value.year, value.month, value.day);

bool _sameDay(DateTime a, DateTime b) =>
    a.year == b.year && a.month == b.month && a.day == b.day;

/// Drops the time of day and stores a single day when the range is one day.
ProfileDateOff normalizeProfileDateOff(ProfileDateOff value) {
  final start = profileDateOnly(value.start);
  final end = value.end == null ? null : profileDateOnly(value.end!);
  if (end == null || _sameDay(start, end)) return ProfileDateOff(start: start);
  if (end.isBefore(start)) return ProfileDateOff(start: end, end: start);
  return ProfileDateOff(start: start, end: end);
}

/// Adds [next] unless the same day or range is already listed, then sorts.
List<ProfileDateOff> withProfileDateOff(
  List<ProfileDateOff> current,
  ProfileDateOff next,
) {
  final normalized = normalizeProfileDateOff(next);
  if (current.any((item) => item == normalized)) return current;
  return [...current, normalized]..sort((a, b) {
    final byStart = a.start.compareTo(b.start);
    if (byStart != 0) return byStart;
    final aEnd = a.end ?? a.start;
    final bEnd = b.end ?? b.start;
    return aEnd.compareTo(bEnd);
  });
}

/// Profile the editor can change. Minutes are local minutes from midnight.
class ProfileDraft {
  const ProfileDraft({
    this.id = '',
    this.name = '',
    this.enabled = true,
    this.scheduled = false,
    this.allDay = false,
    this.dayStartsMinute = 0,
    this.days = const {0, 1, 2, 3, 4},
    this.startMinute = 9 * 60,
    this.endMinute = 17 * 60,
    this.rules = const [],
    this.hideFromAll = false,
    this.deviceScope = 'all',
    this.disabledDates = const [],
  });

  final String id;
  final String name;
  final bool enabled;

  /// False means it is on whenever it is enabled.
  final bool scheduled;

  /// When true on a scheduled profile, spans each selected weekday's full usage
  /// day (starting at [dayStartsMinute]) instead of [startMinute]..[endMinute].
  final bool allDay;

  /// Usage day rollover minute from settings (e.g. 240 for 4:00 am).
  final int dayStartsMinute;
  final Set<int> days;
  final int startMinute;
  final int endMinute;

  /// Summaries of the rules that belong to it.
  final List<String> rules;

  /// When set, All and Night omit this profile's rules until the device is unlocked.
  final bool hideFromAll;

  /// Cross-platform scope: `'all'`, `'android'`, or `'linux'`.
  final String deviceScope;

  /// Local days or inclusive ranges when this profile stays off.
  final List<ProfileDateOff> disabledDates;
}
