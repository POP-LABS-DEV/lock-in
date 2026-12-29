package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PassEndDelayTest {
    @Test
    fun aWallAheadOfTheGrantDoesNotArmAZeroDelay() {
        val ends = 1_800_000L
        val trusted = ends - 60_000L
        val wall = ends + 5_000L
        assertEquals(60_000L, passEndDelay(ends, trusted))
        assertTrue(passEndDelay(ends, wall) <= 0L)
    }
}
