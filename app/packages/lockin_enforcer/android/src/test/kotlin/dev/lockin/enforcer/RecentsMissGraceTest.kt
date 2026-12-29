package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RecentsMissGraceTest {
    @Test
    fun missGraceRequiresElapsedTimeNotTwoFrames() {
        assertFalse(recentsMissExpired(firstMissAtUptimeMs = 0L, nowUptimeMs = 1_000L, graceMs = 350L))
        assertFalse(recentsMissExpired(firstMissAtUptimeMs = 1_000L, nowUptimeMs = 1_200L, graceMs = 350L))
        assertFalse(recentsMissExpired(firstMissAtUptimeMs = 1_000L, nowUptimeMs = 1_349L, graceMs = 350L))
        assertTrue(recentsMissExpired(firstMissAtUptimeMs = 1_000L, nowUptimeMs = 1_350L, graceMs = 350L))
    }

    @Test
    fun carouselMoveIgnoresEntryJitterBelowThreshold() {
        val prior = PaneRect(160, 400, 920, 1950)
        val jitter = PaneRect(170, 400, 930, 1950)
        val displayWidth = 1080
        val threshold = (displayWidth * 3) / 100
        assertTrue(RecentsCardFinder.horizontalCardShift(prior, jitter, displayWidth) <= threshold)

        val slid = PaneRect(160 + threshold + 1, 400, 920 + threshold + 1, 1950)
        assertTrue(RecentsCardFinder.horizontalCardShift(prior, slid, displayWidth) > threshold)
    }
}
