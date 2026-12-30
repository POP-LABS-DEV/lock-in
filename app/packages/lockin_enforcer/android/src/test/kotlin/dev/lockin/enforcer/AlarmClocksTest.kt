package dev.lockin.enforcer

import android.app.PendingIntent
import android.content.Intent
import dev.lockin.proto.alarm.v1.AlarmClock
import dev.lockin.proto.alarm.v1.AlarmSync
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AlarmClocksTest {
    @Test
    fun audibleAndQuietClocksKeepSeparateKinds() {
        val sync = AlarmSync.newBuilder()
            .addClocks(clock("one", 5_000, true))
            .addClocks(clock("two", 9_000, false))
            .addCancelledIds("gone")
            .build()
        val commands = AlarmClocks.commands(sync)
        assertEquals(2, commands.sets.size)
        assertEquals(listOf("gone"), commands.cancels)
        assertFalse(commands.cancels.contains("one"))
        assertFalse(commands.cancels.contains("two"))

        val first = commands.sets[0]
        val again = AlarmClocks.commands(sync).sets[0]
        assertEquals(AlarmClocks.Kind.Audible, first.kind)
        assertEquals("one", first.planId)
        assertEquals(5_000L, first.atUnixMs)
        assertEquals(AlarmClocks.ACTION, first.action)
        assertEquals("lockin://alarm/one", first.dataUri)
        assertEquals(first.action, again.action)
        assertEquals(first.dataUri, again.dataUri)

        val second = commands.sets[1]
        assertEquals(AlarmClocks.Kind.Quiet, second.kind)
        assertEquals("lockin://alarm/two", second.dataUri)
        assertFalse(first.dataUri == second.dataUri)
    }

    @Test
    fun pendingFlagsUpdateOrStayImmutable() {
        val flags = AlarmClocks.PENDING_FLAGS
        val updates = flags and PendingIntent.FLAG_UPDATE_CURRENT != 0
        val immutable = flags and PendingIntent.FLAG_IMMUTABLE != 0
        assertTrue(updates || immutable)
    }

    @Test
    fun policyWakeFireRequestsOneEvaluation() {
        val store = byteArrayOf(4, 3, 2, 1)
        val seeded = store.copyOf()
        var evaluations = 0
        val kept = AlarmClocks.onQuietFire(AlarmClocks.POLICY_WAKE, store) { evaluations += 1 }
        assertEquals(1, evaluations)
        assertArrayEquals(seeded, kept)
        assertArrayEquals(seeded, store)

        evaluations = 0
        val companion = AlarmClocks.onQuietFire("companion", store) { evaluations += 1 }
        val night = AlarmClocks.onQuietFire("night", store) { evaluations += 1 }
        assertEquals(0, evaluations)
        assertArrayEquals(seeded, companion)
        assertArrayEquals(seeded, night)
        assertArrayEquals(seeded, store)
    }

    @Test
    fun bootAndAStaleTickDoNotPlay() {
        val now = 1_700_000_000_000L
        assertTrue(AlarmClocks.defersRing(Intent.ACTION_BOOT_COMPLETED, 0L, now))
        assertTrue(AlarmClocks.defersRing(Intent.ACTION_LOCKED_BOOT_COMPLETED, now, now))
        assertTrue(AlarmClocks.defersRing(Intent.ACTION_TIME_CHANGED, 0L, now))
        assertTrue(AlarmClocks.defersRing(Intent.ACTION_TIMEZONE_CHANGED, 0L, now))
        assertTrue(AlarmClocks.defersRing(Intent.ACTION_MY_PACKAGE_REPLACED, 0L, now))
        assertFalse(AlarmClocks.defersRing(AlarmClocks.ACTION, now, now + 1_000L))
        assertTrue(
            AlarmClocks.defersRing(
                AlarmClocks.ACTION,
                now,
                now + AlarmClocks.STALE_RING_MS + 1,
            ),
        )
        assertFalse(AlarmClocks.defersRing(AlarmClocks.ACTION, 0L, now))
    }

    @Test
    fun aZeroStampIsNotAClock() {
        val sync = AlarmSync.newBuilder()
            .addClocks(clock("skip", 0, true))
            .build()
        assertTrue(AlarmClocks.commands(sync).sets.isEmpty())
    }

    private fun clock(planId: String, atUnixMs: Long, audible: Boolean): AlarmClock =
        AlarmClock.newBuilder()
            .setPlanId(planId)
            .setAtUnixMs(atUnixMs)
            .setAudible(audible)
            .build()
}
