package dev.lockin.enforcer

import dev.lockin.wear.HrFrame
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WearableFactsTest {
    private val now = 1_700_000_000_000L

    @Test
    fun hourWindowKeepsTheNewestRateAndBothMaxes() {
        val facts = wearableFacts(
            listOf(
                HrPoint(now - 50 * 60_000L, 110),
                HrPoint(now - 10 * 60_000L, 132),
                HrPoint(now - 2 * 60_000L, 101),
            ),
            now,
            linked = true,
        ).associateBy { it.id }

        assertEquals(101L, facts["hr_bpm"]?.intValue)
        assertEquals(132L, facts["hr_max_15m"]?.intValue)
        assertEquals(132L, facts["hr_max_60m"]?.intValue)
        assertEquals(120L, facts["sample_age_s"]?.intValue)
        assertEquals(true, facts["watch_linked"]?.boolValue)
    }

    @Test
    fun fifteenMinuteMaxIsZeroWhenThatWindowIsEmpty() {
        val facts = wearableFacts(
            listOf(HrPoint(now - 20 * 60_000L, 140)),
            now,
            linked = false,
        ).associateBy { it.id }

        assertEquals(140L, facts["hr_bpm"]?.intValue)
        assertEquals(0L, facts["hr_max_15m"]?.intValue)
        assertEquals(140L, facts["hr_max_60m"]?.intValue)
        assertEquals(false, facts["watch_linked"]?.boolValue)
    }

    @Test
    fun samplesOlderThanAnHourPublishNothing() {
        val facts = wearableFacts(
            listOf(HrPoint(now - WEARABLE_WINDOW_60_MS - 1L, 180)),
            now,
            linked = true,
        )
        assertEquals(emptyList<WearableFact>(), facts)
    }

    @Test
    fun frameRoundTripMatchesTheSharedVector() {
        val encoded = HrFrame.encode(bpm = 128, status = HrFrame.STATUS_OK, unixMs = now)
        val sample = HrFrame.decode(encoded)
        assertEquals(12, encoded.size)
        assertEquals(1, encoded[0].toInt())
        assertEquals(128, sample?.bpm)
        assertEquals(HrFrame.STATUS_OK, sample?.status)
        assertEquals(now, sample?.unixMs)
    }

    @Test
    fun frameRejectsAShortOrForeignBuffer() {
        assertNull(HrFrame.decode(byteArrayOf(1, 2, 3)))
        val foreign = HrFrame.encode(90, HrFrame.STATUS_OK, now)
        foreign[0] = 9
        assertNull(HrFrame.decode(foreign))
    }
}
