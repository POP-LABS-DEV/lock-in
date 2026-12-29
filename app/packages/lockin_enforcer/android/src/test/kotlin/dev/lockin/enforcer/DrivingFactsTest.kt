package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DrivingFactsTest {
    private val settings = DrivingSettings(
        capKmh = 100,
        graceKmh = 10,
        tripOnKmh = 25,
        tripOffKmh = 5,
        tripOffMinutes = 1,
    )

    private fun fix(speed: Double, ok: Boolean = true) = DrivingFix(
        speedKmh = speed,
        accuracyM = if (ok) 10f else 80f,
        speedAccuracyMps = if (ok) 1f else 5f,
        ageMs = if (ok) 500L else 10_000L,
        hasSpeed = true,
    )

    @Test
    fun tripTurnsOnAtThreshold() {
        val (_, tick) = drivingTick(settings, DrivingHoldState(), fix(30.0), null, 1)
        assertTrue(tick.tripActive)
        assertTrue(tick.gpsOk)
        assertEquals(30, tick.speedKmh)
    }

    @Test
    fun tripTurnsOffAfterHoldBelow() {
        var state = DrivingHoldState(tripActive = true)
        repeat(59) {
            val step = drivingTick(settings, state, fix(3.0), null, 1)
            state = step.first
        }
        assertTrue(state.tripActive)
        val (done, tick) = drivingTick(settings, state, fix(3.0), null, 1)
        assertFalse(done.tripActive)
        assertFalse(tick.tripActive)
    }

    @Test
    fun badGpsFailsOpenOnOverTimers() {
        val prior = DrivingHoldState(overCapForS = 12, tripActive = true)
        val (next, tick) = drivingTick(settings, prior, fix(140.0, ok = false), 80, 2)
        assertEquals(0, next.overCapForS)
        assertEquals(0, tick.overCapForS)
        assertFalse(tick.gpsOk)
        assertEquals(0, tick.overLimitForS)
    }

    @Test
    fun overCapAccumulatesWhenTrusted() {
        val (next, tick) = drivingTick(settings, DrivingHoldState(tripActive = true), fix(130.0), null, 2)
        assertEquals(2, next.overCapForS)
        assertEquals(2, tick.overCapForS)
        // 130 - 100 - 10 = 20 over grace
        assertTrue(tick.speedKmh >= 120)
    }

    @Test
    fun passengerModeClearsOver() {
        val passenger = settings.copy(passengerMode = true)
        val (next, tick) = drivingTick(
            passenger,
            DrivingHoldState(tripActive = true, overCapForS = 9),
            fix(140.0),
            80,
            3,
        )
        assertEquals(0, next.overCapForS)
        assertEquals(0, tick.overLimitForS)
    }

    @Test
    fun manualNotDrivingForcesTripOff() {
        val forced = settings.copy(manualTrip = 2)
        val (_, tick) = drivingTick(forced, DrivingHoldState(tripActive = true), fix(80.0), null, 1)
        assertFalse(tick.tripActive)
    }

    @Test
    fun packSnapFindsEdge() {
        val text = """
            # test
            43.0,-80.0,43.001,-80.0,80
        """.trimIndent()
        val edges = DrivingLimits.parsePack(text)
        assertEquals(1, edges.size)
        assertEquals(80, edges[0].limitKmh)
    }
}
