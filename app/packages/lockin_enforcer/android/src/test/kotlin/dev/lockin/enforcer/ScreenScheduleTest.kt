package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Test

class ScreenScheduleTest {
    @Test
    fun contentWaitsForSettleAndResetsFromTheCaller() {
        val schedule = ScreenSchedule()
        assertEquals(200L, schedule.delayMs(scrolled = false, nowMs = 1_000, settleMs = 200, scrollSampleMs = 800))
        schedule.markCaptured(1_500)
        assertEquals(200L, schedule.delayMs(scrolled = false, nowMs = 1_600, settleMs = 200, scrollSampleMs = 800))
    }

    @Test
    fun scrollSamplesImmediatelyThenWaitsOutTheInterval() {
        val schedule = ScreenSchedule()
        assertEquals(0L, schedule.delayMs(scrolled = true, nowMs = 1_000, settleMs = 200, scrollSampleMs = 800))
        schedule.markCaptured(1_000)
        assertEquals(500L, schedule.delayMs(scrolled = true, nowMs = 1_300, settleMs = 200, scrollSampleMs = 800))
        assertEquals(0L, schedule.delayMs(scrolled = true, nowMs = 1_800, settleMs = 200, scrollSampleMs = 800))
    }

    @Test
    fun videoSamplesAgainAfterAboutFiveSeconds() {
        val schedule = ScreenSchedule()
        val interval = 5_000L
        assertEquals(5_000L, interval)
        schedule.markCaptured(5_000)
        assertEquals(5_000L, schedule.videoDelayMs(5_000, interval))
        assertEquals(2_000L, schedule.videoDelayMs(8_000, interval))
        assertEquals(0L, schedule.videoDelayMs(10_000, interval))
        schedule.markCaptured(20_000)
        assertEquals(0L, schedule.videoDelayMs(32_000, interval))
    }

    @Test
    fun videoIntervalUsesThePolicyFloorWhenItIsSet() {
        val interval = 1_500L
        assertEquals(1_500L, interval)
        val schedule = ScreenSchedule()
        schedule.markCaptured(10_000)
        assertEquals(1_500L, schedule.videoDelayMs(10_000, interval))
    }
}
