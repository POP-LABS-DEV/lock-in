import EventKit
import Foundation

enum CalendarHostIos {
  private static let store = EKEventStore()

  static func requestAccess() {
    if #available(iOS 17.0, *) {
      store.requestFullAccessToEvents { _, _ in }
    } else {
      store.requestAccess(to: .event) { _, _ in }
    }
  }

  static func refresh() {
    _ = list()
    _ = daySummary(nowUnixMs: Int64(Date().timeIntervalSince1970 * 1000))
  }

  static func allowed() -> Bool {
    let status = EKEventStore.authorizationStatus(for: .event)
    if #available(iOS 17.0, *) {
      return status == .fullAccess || status == .authorized
    }
    return status == .authorized
  }

  static func list() -> [CalendarRow] {
    guard allowed() else { return [] }
    return store.calendars(for: .event).map { calendar in
      CalendarRow(
        id: calendar.calendarIdentifier,
        name: calendar.title,
        writable: calendar.allowsContentModifications)
    }
  }

  static func daySummary(nowUnixMs: Int64) -> CalendarDaySummary {
    guard allowed() else { return CalendarDaySummary(entries: [], gaps: [], suggestions: []) }
    let now = Date(timeIntervalSince1970: TimeInterval(nowUnixMs) / 1000)
    let start = Calendar.current.startOfDay(for: now)
    let end = Calendar.current.date(byAdding: .day, value: 1, to: start) ?? now
    let predicate = store.predicateForEvents(withStart: start, end: end, calendars: nil)
    let events = store.events(matching: predicate).sorted { $0.startDate < $1.startDate }
    let entries = events.map { event in
      CalendarEntry(
        eventId: event.eventIdentifier,
        title: event.title,
        note: event.notes,
        startMs: Int64(event.startDate.timeIntervalSince1970 * 1000),
        endMs: Int64(event.endDate.timeIntervalSince1970 * 1000),
        autoLogged: (event.notes ?? "").contains("lockin-auto"))
    }
    return CalendarDaySummary(entries: entries, gaps: gaps(events: events, start: start, end: min(now, end)), suggestions: [])
  }

  static func write(startMs: Int64, endMs: Int64, title: String, note: String, eventId: String) throws
  {
    guard allowed() else {
      throw PigeonError(code: "calendar", message: "Calendar access is off.", details: nil)
    }
    let event: EKEvent
    if !eventId.isEmpty, let existing = store.event(withIdentifier: eventId) {
      event = existing
    } else {
      event = EKEvent(eventStore: store)
      event.calendar = store.defaultCalendarForNewEvents
    }
    event.title = title
    event.notes = note
    event.startDate = Date(timeIntervalSince1970: TimeInterval(startMs) / 1000)
    event.endDate = Date(timeIntervalSince1970: TimeInterval(endMs) / 1000)
    try store.save(event, span: .thisEvent)
  }

  private static func gaps(events: [EKEvent], start: Date, end: Date) -> [CalendarGapSpan] {
    var cursor = start
    var out: [CalendarGapSpan] = []
    for event in events {
      if event.startDate > cursor {
        out.append(
          CalendarGapSpan(
            startMs: Int64(cursor.timeIntervalSince1970 * 1000),
            endMs: Int64(event.startDate.timeIntervalSince1970 * 1000)))
      }
      if event.endDate > cursor { cursor = event.endDate }
    }
    if end > cursor {
      out.append(
        CalendarGapSpan(
          startMs: Int64(cursor.timeIntervalSince1970 * 1000),
          endMs: Int64(end.timeIntervalSince1970 * 1000)))
    }
    return out
  }
}
