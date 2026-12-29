package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CalendarFactsTest {
    private val minute = CALENDAR_MINUTE_MS
    private val dayStart = 1_700_000_000_000L

    @Test
    fun graceWindowClearsGaps() {
        val facts = calendarFacts(
            intervals = emptyList(),
            dayStartMs = dayStart,
            nowMs = dayStart + 20 * minute,
            graceMinutes = 30,
        )
        assertTrue(facts.gaps.isEmpty())
        assertEquals(0L, facts.unloggedMinutesToday)
        assertEquals(0L, facts.largestGapMinutes)
        assertEquals(0L, facts.unloggedGapCount)
        assertEquals(-1L, facts.minutesSinceLastEntry)
    }

    @Test
    fun nothingEndedTodayIsMinusOne() {
        val facts = calendarFacts(emptyList(), dayStart, dayStart + 90 * minute, graceMinutes = 0)
        assertEquals(-1L, facts.minutesSinceLastEntry)
        assertEquals(90L, facts.unloggedMinutesToday)
        assertEquals(1L, facts.unloggedGapCount)
    }

    @Test
    fun overlapsMergeIntoOneCoveredStretch() {
        val facts = calendarFacts(
            listOf(
                ActualInterval(dayStart, dayStart + 100 * minute),
                ActualInterval(dayStart + 50 * minute, dayStart + 150 * minute),
            ),
            dayStart,
            dayStart + 150 * minute,
            graceMinutes = 0,
        )
        assertTrue(facts.gaps.isEmpty())
        assertEquals(0L, facts.unloggedMinutesToday)
        assertEquals(0L, facts.minutesSinceLastEntry)
    }

    @Test
    fun allDayEventDoesNotCoverTime() {
        val facts = calendarFacts(
            listOf(ActualInterval(dayStart, dayStart + 24 * 60 * minute, allDay = true)),
            dayStart,
            dayStart + 60 * minute,
            graceMinutes = 0,
        )
        assertEquals(60L, facts.unloggedMinutesToday)
        assertEquals(-1L, facts.minutesSinceLastEntry)
    }

    @Test
    fun eventCrossingDayStartCountsOnlyToday() {
        val facts = calendarFacts(
            listOf(ActualInterval(dayStart - 60 * minute, dayStart + 60 * minute)),
            dayStart,
            dayStart + 120 * minute,
            graceMinutes = 0,
        )
        assertEquals(1, facts.gaps.size)
        assertEquals(dayStart + 60 * minute, facts.gaps.single().startMs)
        assertEquals(dayStart + 120 * minute, facts.gaps.single().endMs)
        assertEquals(60L, facts.largestGapMinutes)
        assertEquals(60L, facts.minutesSinceLastEntry)
    }

    @Test
    fun graceLeavesTheRecentStretchUncounted() {
        val facts = calendarFacts(
            listOf(ActualInterval(dayStart, dayStart + 60 * minute)),
            dayStart,
            dayStart + 120 * minute,
            graceMinutes = 30,
        )
        assertEquals(1, facts.gaps.size)
        assertEquals(dayStart + 60 * minute, facts.gaps.single().startMs)
        assertEquals(dayStart + 90 * minute, facts.gaps.single().endMs)
        assertEquals(30L, facts.unloggedMinutesToday)
        assertEquals(60L, facts.minutesSinceLastEntry)
    }

    @Test
    fun twoGapsReportTheLargestAndTheCount() {
        val facts = calendarFacts(
            listOf(
                ActualInterval(dayStart + 30 * minute, dayStart + 60 * minute),
                ActualInterval(dayStart + 90 * minute, dayStart + 100 * minute),
            ),
            dayStart,
            dayStart + 180 * minute,
            graceMinutes = 0,
        )
        assertEquals(3L, facts.unloggedGapCount)
        assertEquals(80L, facts.largestGapMinutes)
        assertEquals(30L + 30L + 80L, facts.unloggedMinutesToday)
        assertEquals(80L, facts.minutesSinceLastEntry)
    }
}
