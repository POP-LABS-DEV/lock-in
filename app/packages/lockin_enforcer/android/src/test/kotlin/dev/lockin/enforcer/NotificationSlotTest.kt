package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationSlotTest {
    private val slot = NotificationSlot<Any>()
    private val vpn = LockinNotificationHub.Entry(
        source = "vpn",
        priority = 40,
        title = "Local networking",
        detail = "Protecting traffic",
        channelId = "network",
        channelName = "Network",
        importance = 2,
        foreground = true,
        ongoing = true,
        category = null,
        visibility = null,
        contentIntent = null,
        deleteIntent = null,
        progress = null,
        indeterminate = false,
        actions = emptyList(),
        smallIcon = 1,
    )
    private var sends = 0
    private fun publish(snapshot: NotificationTelemetry = NotificationTelemetry(), now: Long = 100_000L) =
        slot.publish(checkNotNull(slot.frame()), snapshot, now) {
            sends++
            Any()
        }

    @Test
    fun vpnBurstBuildsOnceAndReturnsTheSameForegroundNotification() {
        assertTrue(slot.put(vpn))
        val original = publish()
        repeat(10_000) {
            assertFalse(slot.put(vpn.copy()))
            assertSame(original, publish())
        }
        assertEquals(1, sends)
        slot.put(vpn.copy(title = "Traffic blocked"))
        publish()
        assertEquals(2, sends)
    }

    @Test
    fun visibleCardsProgressAndAlarmTransitionsAreImmediate() {
        slot.put(vpn)
        publish()
        slot.put(vpn.copy(source = "warning:one", priority = 30))
        publish()
        val model = vpn.copy(source = "model-download", priority = 50, progress = 1)
        slot.put(model)
        publish()
        slot.put(model.copy(progress = 2))
        publish()
        val alarm = vpn.copy(source = "alarm:wake", priority = 100)
        slot.put(alarm)
        publish()
        assertEquals(5, sends)
        slot.put(model.copy(progress = 3))
        publish()
        assertEquals(5, sends)
        slot.remove(alarm.source)
        assertEquals(3, slot.frame()?.selected?.progress)
        publish()
        assertEquals(6, sends)
    }

    @Test
    fun onlyDisplayedTelemetryChangesAndTimerExpiryRepaint() {
        slot.put(vpn)
        val snapshot = NotificationTelemetry(
            screenMsToday = 60_000L,
            bedtimeMinute = 120,
            bedtimeInMs = 601_000L,
            passEndsAtUnixMs = 101_000L,
            lastEvent = "dns: example.test",
            lastEventAtUnixMs = 100_000L,
        )
        publish(snapshot)
        publish(snapshot.copy(screenMsToday = 60_100L, bedtimeInMs = 600_900L, lastEventAtUnixMs = 100_100L), 100_100L)
        assertEquals(1, sends)
        publish(snapshot, 101_000L)
        publish(snapshot.copy(vpnDown = true), 101_000L)
        assertEquals(3, sends)
    }

    @Test
    fun aFailedSendDoesNotPoisonRetriesAndClearForgetsThePreviousPost() {
        slot.put(vpn)
        assertThrows(IllegalStateException::class.java) {
            slot.publish(checkNotNull(slot.frame()), NotificationTelemetry(), 1L) { error("send failed") }
        }
        publish()
        slot.clear()
        assertNull(slot.frame())
        slot.put(vpn)
        publish()
        assertEquals(2, sends)
    }
}
