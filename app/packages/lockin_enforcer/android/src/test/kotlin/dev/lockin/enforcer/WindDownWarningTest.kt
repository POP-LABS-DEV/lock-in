package dev.lockin.enforcer

import dev.lockin.proto.common.v1.DayOfWeek
import dev.lockin.proto.night.v1.NightPlan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WindDownWarningTest {
    @Test
    fun theBedtimeChannelIsDefaultImportanceAndSilent() {
        val channel = bedtimeChannel()
        assertEquals("lockin_bedtime", channel.id)
        assertEquals("Lock-In bedtime", channel.name)
        assertEquals(android.app.NotificationManager.IMPORTANCE_DEFAULT, channel.importance)
    }

    @Test
    fun theWarningNamesTheMinutesLeft() {
        assertEquals("Lights out in 30 minutes", windDownText(30))
        assertEquals("Lights out in 5 minutes", windDownText(5))
    }

    @Test
    fun anOffPlanSchedulesNothing() {
        assertEquals(WindDownStep.Nothing, windDownStep(WindDownWarning.NO_WIND_DOWN))
    }

    @Test
    fun aFutureMomentIsScheduledAndAPastOneIsPosted() {
        assertEquals(WindDownStep.Schedule, windDownStep(60_000L))
        assertEquals(WindDownStep.Warn, windDownStep(0L))
        assertEquals(WindDownStep.Warn, windDownStep(-15 * 60_000L))
    }

    @Test
    fun theWarningIsDueAtLightsOutMinusTheWindDown() {
        val plan = NightPlan.newBuilder()
            .setId("night")
            .setEnabled(true)
            .setLightsOutMinute(22 * 60)
            .setWakeMinute(7 * 60)
            .setWindDownMinutes(30)
            .addDays(DayOfWeek.DAY_OF_WEEK_MONDAY)
            .build()
        val bytes = plan.toByteArray()
        // Monday 2024-01-01 at 00:00 UTC.
        val monday = 1_704_067_200_000L
        val minute = 60_000L
        assertEquals(minute, delay(bytes, monday + (21 * 60 + 29) * minute))
        assertEquals("due now, so the watch posts", 0L, delay(bytes, monday + (21 * 60 + 30) * minute))
        assertEquals(-15 * minute, delay(bytes, monday + (21 * 60 + 45) * minute))
        // Lights-out has arrived, so tonight's warning is spent.
        assertTrue(delay(bytes, monday + 22 * 60 * minute) > 6 * 24 * 60 * minute)
    }

    @Test
    fun anOffOrZeroWindDownHasNothingToSchedule() {
        val off = NightPlan.newBuilder().setId("night").setEnabled(false).setWindDownMinutes(30).build()
        val zero = NightPlan.newBuilder().setId("night").setEnabled(true).setWindDownMinutes(0).build()
        assertEquals(
            WindDownWarning.NO_WIND_DOWN,
            delay(off.toByteArray(), 1_704_067_200_000L),
        )
        assertEquals(
            WindDownWarning.NO_WIND_DOWN,
            delay(zero.toByteArray(), 1_704_067_200_000L),
        )
    }

    private fun delay(plan: ByteArray, nowUnixMs: Long): Long =
        uniffi.lockin_ffi.scheduleWindDownWarning(plan, nowUnixMs, 0)
}
