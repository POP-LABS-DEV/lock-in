package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenConfirmTest {
    @Test
    fun aSingleHitDoesNotBlock() {
        val confirm = ScreenConfirm()
        assertFalse(confirm.onBlock("maps", instant = false))
        assertTrue(confirm.pending)
        assertTrue(confirm.onMiss("maps"))
        assertFalse(confirm.onMiss("maps"))
        assertFalse(confirm.pending)
    }

    @Test
    fun aSecondHitConfirmsEvenAfterACleanFrame() {
        val confirm = ScreenConfirm()
        assertFalse(confirm.onBlock("namida", instant = false))
        assertTrue(confirm.onMiss("namida"))
        assertTrue(confirm.onBlock("namida", instant = false))
        assertFalse(confirm.pending)
    }

    @Test
    fun anInstantHitBlocksWithoutARecheck() {
        val confirm = ScreenConfirm()
        assertTrue(ScreenConfirm.instant(0.92f, 0.95f))
        assertTrue(confirm.onBlock("browser", instant = true))
        assertFalse(confirm.pending)
    }

    @Test
    fun instantRequiresBothMarqoAndFreepikHighThresholds() {
        assertTrue(ScreenConfirm.instant(0.90f, 0.85f))
        assertFalse(ScreenConfirm.instant(0.92f, 0.84f))
        assertFalse(ScreenConfirm.instant(0.89f, 0.95f))
        assertFalse(ScreenConfirm.instant(0.92f, null))
        assertFalse(ScreenConfirm.instant(null, 0.95f))
    }

    @Test
    fun freepikHighParsesOnlyModernObservations() {
        assertEquals(0.05f, ScreenConfirm.freepikHigh("n=0.100,l=0.100,m=0.750,h=0.050"))
        assertEquals(0.95f, ScreenConfirm.freepikHigh("n=0.005,l=0.015,m=0.030,h=0.950"))
        assertNull(ScreenConfirm.freepikHigh("skipped"))
        // Legacy five-class uses `h=` for hentai, not Freepik high.
        assertNull(ScreenConfirm.freepikHigh("h=0.820,p=0.030,s=0.020"))
        assertNull(ScreenConfirm.freepikHigh(""))
    }

    @Test
    fun aChangedPackageCancelsTheCandidate() {
        val confirm = ScreenConfirm()
        assertFalse(confirm.onBlock("maps", instant = false))
        assertFalse(confirm.onMiss("namida"))
        assertFalse(confirm.pending)
    }
}
