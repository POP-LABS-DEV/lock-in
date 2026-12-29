import 'package:flutter/services.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Phone calendar calls. A failure throws [CalendarBridgeException].
class CalendarBridge {
  const CalendarBridge();

  Future<List<CalendarAccount>> listCalendars() {
    return _call(() async {
      final rows = await Enforcer().listCalendars();
      return [
        for (final row in rows)
          if ((row.id ?? '').isNotEmpty)
            CalendarAccount(
              id: row.id!,
              name: (row.name ?? '').isEmpty ? row.id! : row.name!,
              writable: row.writable ?? false,
            ),
      ];
    });
  }

  Future<CalendarDayView> daySummary(int nowUnixMs) {
    return _call(() async {
      final day = await Enforcer().calendarDaySummary(nowUnixMs);
      final plans = <CalendarPlanSuggestion>[
        for (final plan in day.suggestions ?? const <CalendarPlanSuggestion?>[])
          ?plan,
      ];
      return CalendarDayView(
        gaps: [
          for (final gap in day.gaps ?? const <CalendarGapSpan?>[])
            if (gap != null && gap.startMs != null && gap.endMs != null)
              CalendarGap(
                startMs: gap.startMs!,
                endMs: gap.endMs!,
                label: calendarSpanLabel(
                  DateTime.fromMillisecondsSinceEpoch(gap.startMs!),
                  DateTime.fromMillisecondsSinceEpoch(gap.endMs!),
                ),
                planTitle: _planTitle(gap.startMs!, gap.endMs!, plans),
              ),
        ],
        entries: [
          for (final entry in day.entries ?? const <CalendarEntry?>[])
            if (entry != null && (entry.eventId ?? '').isNotEmpty)
              CalendarActual(
                eventId: entry.eventId!,
                title: (entry.title ?? '').isEmpty ? 'Logged' : entry.title!,
                note: entry.note ?? '',
                startMs: entry.startMs ?? 0,
                endMs: entry.endMs ?? 0,
                label: calendarSpanLabel(
                  DateTime.fromMillisecondsSinceEpoch(entry.startMs ?? 0),
                  DateTime.fromMillisecondsSinceEpoch(entry.endMs ?? 0),
                ),
              ),
        ],
      );
    });
  }

  Future<void> writeEntry(CalendarFill fill, {String eventId = ''}) {
    return _call(() async {
      await Enforcer().writeCalendarEntry(
        startMs: fill.startMs,
        endMs: fill.endMs,
        title: fill.title,
        note: manualCalendarNote(fill.note),
        eventId: eventId,
      );
    });
  }

  Future<void> requestAccess() {
    return _call(() => Enforcer().requestCalendarAccess());
  }

  Future<void> refresh() {
    return _call(() => Enforcer().refreshCalendar());
  }
}

/// What [CalendarBridge.daySummary] shows on the quick-log sheet.
class CalendarDayView {
  const CalendarDayView({this.gaps = const [], this.entries = const []});

  final List<CalendarGap> gaps;
  final List<CalendarActual> entries;
}

class CalendarBridgeException implements Exception {
  CalendarBridgeException(this.message);

  final String message;

  @override
  String toString() => message;
}

/// Drops the auto marker so a manual edit is not overwritten later.
String manualCalendarNote(String note) {
  return note
      .split('\n')
      .map((line) => line.trim())
      .where(
        (line) =>
            line.isNotEmpty &&
            line != '[lockin:auto]' &&
            line != 'source=phone',
      )
      .join('\n');
}

String? _planTitle(int start, int end, List<CalendarPlanSuggestion> plans) {
  for (final plan in plans) {
    final from = plan.startMs;
    final to = plan.endMs;
    final title = plan.title?.trim() ?? '';
    if (from == null || to == null || title.isEmpty) continue;
    final overlapStart = start > from ? start : from;
    final overlapEnd = end < to ? end : to;
    if (overlapEnd > overlapStart) return title;
  }
  return null;
}

Future<T> _call<T>(Future<T> Function() body) async {
  try {
    return await body();
  } on PlatformException catch (error) {
    final message = error.message?.trim();
    throw CalendarBridgeException(
      message == null || message.isEmpty ? 'Calendar request failed.' : message,
    );
  }
}
