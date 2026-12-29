package dev.lockin.enforcer

import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PrayerFactsTest {
    private val monday = LocalDate.parse("2026-11-02")
    private val tuesday = monday.plusDays(1)
    private val wednesday = monday.plusDays(2)

    @Test
    fun aDoneFlagChangePostsAfterTheFirstSnapshot() {
        val open = mapOf("morning_done" to false)
        assertFalse(shouldPostPrayerFacts(hadSnapshot = false, previous = emptyMap(), next = open))
        assertFalse(shouldPostPrayerFacts(hadSnapshot = true, previous = open, next = open))
        assertFalse(shouldPostPrayerFacts(hadSnapshot = true, previous = open, next = emptyMap()))
        assertTrue(
            shouldPostPrayerFacts(
                hadSnapshot = true,
                previous = open,
                next = mapOf("morning_done" to true),
            ),
        )
    }

    @Test
    fun anOpenMorningBecomesAMissAtTheNextPrayerDayAndStays() {
        val open = served(monday, morning = RoutineFact(done = false, enabled = true))
        val remembered = refreshPrayer(PrayerMemory(), open, monday, 10 * 60)
        val closed = refreshPrayer(remembered, null, tuesday, PRAYER_SUNRISE_MINUTE)
        assertEquals("2026-11-03", closed.missOn["morning"])
        assertEquals(0, days(closed, "morning", tuesday, PRAYER_SUNRISE_MINUTE))

        val later = refreshPrayer(
            closed,
            served(wednesday, morning = RoutineFact(done = true, enabled = true)),
            wednesday,
            10 * 60,
        )
        assertEquals("2026-11-03", later.missOn["morning"])
        assertEquals(1, days(later, "morning", wednesday, 10 * 60))
    }

    @Test
    fun aDisabledRoutineDoesNotRecordAMiss() {
        val open = served(monday, morning = RoutineFact(done = false, enabled = false))
        val remembered = refreshPrayer(PrayerMemory(), open, monday, 10 * 60)
        val closed = refreshPrayer(remembered, null, tuesday, PRAYER_SUNRISE_MINUTE)
        assertNull(closed.missOn["morning"])
        assertEquals(-1, days(closed, "morning", tuesday, PRAYER_SUNRISE_MINUTE))
    }

    @Test
    fun readingsCloseAtMidnightFromTheStoredDay() {
        val done = served(monday, readingsDone = true)
        val stored = refreshPrayer(PrayerMemory(), done, monday, 22 * 60)
        val next = refreshPrayer(stored, null, tuesday, 30)
        assertNull(next.missOn["readings"])
        assertEquals(-1, days(next, "readings", tuesday, 30))

        val missed = refreshPrayer(
            PrayerMemory(),
            served(monday, readingsDone = false),
            monday,
            22 * 60,
        )
        val after = refreshPrayer(missed, null, tuesday, 30)
        assertEquals("2026-11-03", after.missOn["readings"])
        assertEquals(0, days(after, "readings", tuesday, 30))
    }

    @Test
    fun readingsStayDoneUntilTheUsageResetAndAMissLandsThere() {
        val reset = 4 * 60
        val done = refreshPrayer(
            PrayerMemory(),
            served(monday, readingsDone = true),
            monday,
            22 * 60,
            reset,
        )
        val early = refreshPrayer(
            done,
            served(tuesday, readingsDone = false),
            tuesday,
            30,
            reset,
        )
        assertEquals(true, early.seen?.readingsDone)
        assertEquals("2026-11-02", early.seen?.readingsDate)
        assertNull(early.missOn["readings"])
        val still = prayerFacts(early, served(tuesday, readingsDone = false), tuesday, 30, reset)
        assertEquals(true, still.single { it.id == "readings_done" }.boolValue)

        val open = refreshPrayer(
            PrayerMemory(),
            served(monday, readingsDone = false),
            monday,
            22 * 60,
            reset,
        )
        val beforeReset = refreshPrayer(open, null, tuesday, 30, reset)
        assertNull(beforeReset.missOn["readings"])
        val afterReset = refreshPrayer(beforeReset, null, tuesday, reset, reset)
        assertEquals("2026-11-03", afterReset.missOn["readings"])
        assertEquals(0, days(afterReset, "readings", tuesday, reset, reset))
    }

    @Test
    fun staleFalseWithYesterdaysCalendarDateDoesNotClearReadingsBeforeReset() {
        val reset = 4 * 60
        val done = refreshPrayer(
            PrayerMemory(),
            served(monday, readingsDone = true),
            monday,
            22 * 60,
            reset,
        )
        // Reproduces legacy Lychnikon CompletionSnapshotFreshness clearing readingsDone
        // at midnight while leaving calendarDate on Monday.
        val poisoned = served(monday, readingsDone = false)
        val carried = refreshPrayer(done, poisoned, tuesday, 20, reset)
        assertEquals(true, carried.seen?.readingsDone)
        assertEquals("2026-11-02", carried.seen?.readingsDate)
        val still = prayerFacts(carried, poisoned, tuesday, 20, reset)
        assertEquals(true, still.single { it.id == "readings_done" }.boolValue)
    }

    @Test
    fun prayerFactsExpireAtTheNextSixAm() {
        val zone = ZoneId.of("America/Toronto")
        val early = ZonedDateTime.of(2026, 12, 8, 2, 36, 32, 0, zone)
        assertEquals(
            ZonedDateTime.of(2026, 12, 8, 6, 0, 0, 0, zone),
            nextPrayerSunrise(early),
        )
        val atSunrise = ZonedDateTime.of(2026, 12, 8, 6, 0, 0, 0, zone)
        val nextMorning = ZonedDateTime.of(2026, 12, 9, 6, 0, 0, 0, zone)
        assertEquals(nextMorning, nextPrayerSunrise(atSunrise))
        assertEquals(
            nextMorning,
            nextPrayerSunrise(ZonedDateTime.of(2026, 12, 8, 8, 0, 0, 0, zone)),
        )
    }

    @Test
    fun theUsageResetWakesBeforeSunrise() {
        val zone = ZoneId.of("America/Toronto")
        val early = ZonedDateTime.of(2026, 11, 3, 0, 30, 0, 0, zone)
        assertEquals(
            ZonedDateTime.of(2026, 11, 3, 4, 0, 0, 0, zone),
            nextPrayerBoundary(early, 4 * 60),
        )
        val after = ZonedDateTime.of(2026, 11, 3, 5, 0, 0, 0, zone)
        assertEquals(
            ZonedDateTime.of(2026, 11, 3, 6, 0, 0, 0, zone),
            nextPrayerBoundary(after, 4 * 60),
        )
    }

    @Test
    fun aCarriedFileDoesNotEraseStoredReadings() {
        val stored = refreshPrayer(
            PrayerMemory(),
            served(monday, readingsDone = true),
            monday,
            22 * 60,
        )
        val carried = served(monday, readingsDone = false)
        val kept = refreshPrayer(stored, carried, tuesday, 30)
        assertEquals("2026-11-02", kept.seen?.readingsDate)
        assertEquals(true, kept.seen?.readingsDone)
        assertNull(kept.missOn["readings"])
    }

    @Test
    fun aMissingSnapshotKeepsTheDayCountAndDropsTheLiveFlags() {
        val stored = refreshPrayer(
            PrayerMemory(),
            served(monday, morning = RoutineFact(done = false, enabled = true)),
            monday,
            10 * 60,
        )
        val closed = refreshPrayer(stored, null, tuesday, PRAYER_SUNRISE_MINUTE)
        val facts = prayerFacts(closed, null, tuesday, PRAYER_SUNRISE_MINUTE)
        assertEquals(0L, facts.single { it.id == "morning_days_since_miss" }.intValue)
        assertEquals(null, facts.find { it.id == "morning_done" })
    }

    @Test
    fun theMemoryRoundTrips() {
        val memory = refreshPrayer(
            PrayerMemory(),
            served(monday, morning = RoutineFact(done = false, enabled = true), readingsDone = true),
            monday,
            10 * 60,
        )
        val again = decodePrayer(encodePrayer(memory))
        assertEquals(memory, again)
    }

    @Test
    fun aSameDayMemoryKeepsMorningDoneWhenTheProviderIsDown() {
        val remembered = refreshPrayer(
            PrayerMemory(),
            served(monday, morning = RoutineFact(done = true, enabled = true)),
            monday,
            10 * 60,
        )
        val facts = rememberedPrayerFacts(remembered, monday, 10 * 60)
        assertEquals(true, facts.single { it.id == "morning_done" }.boolValue)
    }

    @Test
    fun aPreviousDayMemoryDoesNotInventMorningDone() {
        val remembered = refreshPrayer(
            PrayerMemory(),
            served(monday, morning = RoutineFact(done = true, enabled = true)),
            monday,
            10 * 60,
        )
        val facts = rememberedPrayerFacts(remembered, tuesday, 10 * 60)
        assertNull(facts.find { it.id == "morning_done" })
    }

    @Test
    fun aMissingPrayerProviderDoesNotEscape() {
        assertFalse(prayerObserverRegistered { throw SecurityException("missing provider") })
        assertTrue(prayerObserverRegistered { })
    }

    @Test
    fun servedPreviousEveningDoneWinsAndTracksRetroactiveUpdates() {
        val memory = PrayerMemory()
        val first = served(
            tuesday,
            evening = RoutineFact(done = false, enabled = true),
            previousEveningDone = false,
        )
        val stored = refreshPrayer(memory, first, tuesday, 10 * 60)
        val firstFacts = prayerFacts(stored, first, tuesday, 10 * 60)
        assertEquals(false, firstFacts.single { it.id == "previous_evening_done" }.boolValue)

        val updated = first.copy(previousEveningDone = true)
        val after = refreshPrayer(stored, updated, tuesday, 11 * 60)
        val afterFacts = prayerFacts(after, updated, tuesday, 11 * 60)
        assertEquals(true, afterFacts.single { it.id == "previous_evening_done" }.boolValue)
        assertTrue(
            shouldPostPrayerFacts(
                hadSnapshot = true,
                previous = mapOf("previous_evening_done" to false),
                next = mapOf("previous_evening_done" to true),
            ),
        )
    }

    @Test
    fun oldProviderWithoutPreviousEveningColumnFallsBackToYesterdayMemory() {
        val yesterday = served(monday, evening = RoutineFact(done = true, enabled = true))
        val remembered = refreshPrayer(PrayerMemory(), yesterday, monday, 22 * 60)

        val todayWithoutColumn = served(
            tuesday,
            evening = RoutineFact(done = false, enabled = true),
            previousEveningDone = null,
        )
        val rolled = refreshPrayer(remembered, todayWithoutColumn, tuesday, 8 * 60)
        val facts = prayerFacts(rolled, todayWithoutColumn, tuesday, 8 * 60)
        assertEquals(true, facts.single { it.id == "previous_evening_done" }.boolValue)

        // Subsequent same-day refresh still keeps yesterday's fallback value.
        val later = refreshPrayer(rolled, todayWithoutColumn, tuesday, 12 * 60)
        val laterFacts = prayerFacts(later, todayWithoutColumn, tuesday, 12 * 60)
        assertEquals(true, laterFacts.single { it.id == "previous_evening_done" }.boolValue)
    }

    @Test
    fun missingProviderAfterRolloverReportsYesterdayEveningWithoutInventingToday() {
        val yesterday = served(monday, evening = RoutineFact(done = false, enabled = true))
        val remembered = refreshPrayer(PrayerMemory(), yesterday, monday, 22 * 60)
        val facts = rememberedPrayerFacts(remembered, tuesday, 8 * 60)
        assertEquals(false, facts.single { it.id == "previous_evening_done" }.boolValue)
        assertNull(facts.find { it.id == "evening_done" })
        assertNull(facts.find { it.id == "morning_done" })

        // Two days later, yesterday is unknown so previous_evening_done is absent.
        val tooOld = rememberedPrayerFacts(remembered, wednesday, 8 * 60)
        assertNull(tooOld.find { it.id == "previous_evening_done" })
    }

    @Test
    fun staleYesterdaySnapshotServedAfterSunriseUsesItsOwnEveningDone() {
        val stale = served(
            monday,
            evening = RoutineFact(done = true, enabled = true),
            previousEveningDone = false,
        )
        val facts = prayerFacts(PrayerMemory(), stale, tuesday, PRAYER_SUNRISE_MINUTE + 1)
        assertEquals(true, facts.single { it.id == "previous_evening_done" }.boolValue)
    }

    @Test
    fun previousEveningRoundTripsAndDecodesLegacy13PartLines() {
        for (value in listOf(true, false, null)) {
            val memory = refreshPrayer(
                PrayerMemory(),
                served(tuesday, previousEveningDone = value),
                tuesday,
                9 * 60,
            )
            assertEquals(value, decodePrayer(encodePrayer(memory)).seen?.previousEveningDone)
        }
        val legacy = "v1\nclosedPrayer \nclosedReadings \nseen 2026-11-02 2026-11-02 1 1 0 1 0 0 0 0 2026-11-02 1"
        val decoded = decodePrayer(legacy)
        assertNull(decoded.seen?.previousEveningDone)
        assertEquals(false, decoded.seen?.evening?.done)
    }

    private fun days(
        memory: PrayerMemory,
        id: String,
        civil: LocalDate,
        minute: Int,
        dayStartsMinute: Int = 0,
    ): Long =
        prayerFacts(memory, null, civil, minute, dayStartsMinute)
            .single { it.id == "${id}_days_since_miss" }
            .intValue!!

    private fun served(
        day: LocalDate,
        morning: RoutineFact = RoutineFact(done = true, enabled = true),
        evening: RoutineFact = RoutineFact(done = true, enabled = false),
        readingsDone: Boolean = true,
        previousEveningDone: Boolean? = null,
    ): ServedSnapshot = ServedSnapshot(
        liturgicalDate = day.toString(),
        calendarDate = day.toString(),
        morning = morning,
        evening = evening,
        weekday = RoutineFact(done = false, enabled = false),
        plains = RoutineFact(done = false, enabled = false),
        readingsDone = readingsDone,
        previousEveningDone = previousEveningDone,
    )
}
