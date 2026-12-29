package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationFormatTest {
    @Test
    fun compactBytesUsesShortUnits() {
        assertEquals("500B", NotificationFormat.compactBytes(500))
        assertEquals("1.5K", NotificationFormat.compactBytes(1_500))
        assertEquals("142M", NotificationFormat.compactBytes(142_000_000))
        assertEquals("3.1M", NotificationFormat.compactBytes(3_100_000))
    }

    @Test
    fun netTrafficJoinsAllowAndDrop() {
        assertEquals("142M/3.1M", NotificationFormat.netTraffic(142_000_000, 3_100_000))
    }

    @Test
    fun durationShortFormatsHoursAndMinutes() {
        assertEquals("<1m", NotificationFormat.durationShort(30_000))
        assertEquals("18m", NotificationFormat.durationShort(18 * 60_000L))
        assertEquals("2h 18m", NotificationFormat.durationShort((2 * 60 + 18) * 60_000L))
    }

    @Test
    fun clockMinuteZeroPads() {
        assertEquals("22:30", NotificationFormat.clockMinute(22 * 60 + 30))
        assertEquals("00:05", NotificationFormat.clockMinute(5))
    }

    @Test
    fun relativeAgeUsesSecondsThenMinutes() {
        assertEquals("just now", NotificationFormat.relativeAge(500))
        assertEquals("4s ago", NotificationFormat.relativeAge(4_000))
        assertEquals("2m ago", NotificationFormat.relativeAge(120_000))
    }

    @Test
    fun screenDeltaComparesAgainstAverage() {
        assertEquals("no history", NotificationFormat.screenDelta(0, 0))
        assertEquals("today", NotificationFormat.screenDelta(60_000, 0))
        assertEquals("-24% vs 7d", NotificationFormat.screenDelta(760_000, 1_000_000))
        assertEquals("+25% vs 7d", NotificationFormat.screenDelta(1_250_000, 1_000_000))
    }

    @Test
    fun bedtimeLineKeepsProfileOptional() {
        assertEquals(
            "Bedtime 22:30 (in 3h 12m)",
            NotificationFormat.bedtimeLine(22 * 60 + 30, (3 * 60 + 12) * 60_000L, ""),
        )
        assertTrue(
            NotificationFormat.bedtimeLine(22 * 60 + 30, 60_000L, "Work").endsWith("· Work"),
        )
    }

    @Test
    fun publicNetworkLabelRedactsUpstreamNames() {
        assertEquals("VPN Verified", NotificationFormat.publicNetworkLabel("Tunnel established"))
        assertEquals("VPN Blocked", NotificationFormat.publicNetworkLabel("Traffic blocked"))
        assertEquals("VPN", NotificationFormat.publicNetworkLabel("Unknown"))
        assertEquals("VPN Active", NotificationFormat.publicNetworkLabel("Something custom"))
    }
}
