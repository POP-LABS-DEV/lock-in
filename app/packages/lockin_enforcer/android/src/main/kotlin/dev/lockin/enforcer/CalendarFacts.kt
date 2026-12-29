package dev.lockin.enforcer

internal data class ActualInterval(
    val startMs: Long,
    val endMs: Long,
    val allDay: Boolean = false,
)

internal data class CalendarGap(
    val startMs: Long,
    val endMs: Long,
)

internal data class CalendarFactSet(
    val unloggedMinutesToday: Long,
    val largestGapMinutes: Long,
    val minutesSinceLastEntry: Long,
    val unloggedGapCount: Long,
    val gaps: List<CalendarGap>,
)

/**
 * Unlogged stretches from [dayStartMs] through now minus [graceMinutes].
 * All-day events do not cover time. Overlaps merge. Inside the grace window
 * every gap metric is zero. [CalendarFactSet.minutesSinceLastEntry] is -1
 * when no timed event ended today.
 */
internal fun calendarFacts(
    intervals: List<ActualInterval>,
    dayStartMs: Long,
    nowMs: Long,
    graceMinutes: Int,
): CalendarFactSet {
    val since = minutesSinceLastEntry(intervals, dayStartMs, nowMs)
    val graceMs = graceMinutes.coerceAtLeast(0) * CALENDAR_MINUTE_MS
    if (nowMs < dayStartMs + graceMs) {
        return CalendarFactSet(0, 0, since, 0, emptyList())
    }
    val horizon = nowMs - graceMs
    if (horizon <= dayStartMs) {
        return CalendarFactSet(0, 0, since, 0, emptyList())
    }
    val covered = mergeCovered(intervals, dayStartMs, horizon)
    val gaps = ArrayList<CalendarGap>()
    var cursor = dayStartMs
    for (span in covered) {
        if (span.startMs - cursor >= CALENDAR_MINUTE_MS) {
            gaps += CalendarGap(cursor, span.startMs)
        }
        cursor = maxOf(cursor, span.endMs)
    }
    if (horizon - cursor >= CALENDAR_MINUTE_MS) {
        gaps += CalendarGap(cursor, horizon)
    }
    val minutes = gaps.map { (it.endMs - it.startMs) / CALENDAR_MINUTE_MS }
    return CalendarFactSet(
        unloggedMinutesToday = minutes.sum(),
        largestGapMinutes = minutes.maxOrNull() ?: 0L,
        minutesSinceLastEntry = since,
        unloggedGapCount = gaps.size.toLong(),
        gaps = gaps,
    )
}

private data class Cover(val startMs: Long, val endMs: Long)

private fun mergeCovered(
    intervals: List<ActualInterval>,
    dayStartMs: Long,
    horizon: Long,
): List<Cover> {
    val clipped = intervals.mapNotNull { interval ->
        if (interval.allDay || interval.endMs <= interval.startMs) return@mapNotNull null
        val start = maxOf(interval.startMs, dayStartMs)
        val end = minOf(interval.endMs, horizon)
        if (end <= start) null else Cover(start, end)
    }.sortedBy { it.startMs }
    if (clipped.isEmpty()) return emptyList()
    val merged = ArrayList<Cover>()
    var current = clipped.first()
    for (span in clipped.drop(1)) {
        if (span.startMs <= current.endMs) {
            current = current.copy(endMs = maxOf(current.endMs, span.endMs))
        } else {
            merged += current
            current = span
        }
    }
    merged += current
    return merged
}

private fun minutesSinceLastEntry(
    intervals: List<ActualInterval>,
    dayStartMs: Long,
    nowMs: Long,
): Long {
    val ended = intervals
        .filter { !it.allDay && it.endMs in dayStartMs..nowMs && it.endMs > it.startMs }
        .maxOfOrNull { it.endMs }
        ?: return -1L
    return (nowMs - ended) / CALENDAR_MINUTE_MS
}
