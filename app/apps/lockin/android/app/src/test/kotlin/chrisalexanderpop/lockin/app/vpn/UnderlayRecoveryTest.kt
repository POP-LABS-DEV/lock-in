package chrisalexanderpop.lockin.app.vpn

import chrisalexanderpop.lockin.app.vpn.LockdownWatch.NetworkChurnState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UnderlayRecoveryTest {
    private val wifi = Underlay(17, NetworkChurnState.CONNECTED_WIFI, true)
    private val cell = Underlay(19, NetworkChurnState.CONNECTED_CELL, true)
    private val offline = Underlay(null, NetworkChurnState.DISCONNECTED, false)

    @Test
    fun wifiLossThenMobileRecoveryNeedsNewProtectedSocketAndValidation() {
        val state = UnderlayRecovery()
        assertTrue(state.observe(wifi, "", 0).rebind)
        assertTrue(state.rebound())
        val lost = state.observe(offline, "", 1)
        assertTrue(lost.retire)
        assertTrue(lost.reportLoss)
        assertFalse(state.canRebind(2))
        assertFalse(state.rebound())
        assertFalse(state.observe(offline, "", 2).reportLoss)
        assertTrue(state.observe(cell.copy(validated = false), "", 3).rebind)
        assertFalse(state.rebound())
        assertTrue(state.observe(cell, "", 4).rebind)
        assertTrue(state.rebound())
        // A late onLost(wifi) causes a fresh sample; cellular is still current.
        assertEquals(UnderlayRecovery.Change(false, false, false), state.observe(cell, "", 5))
        val restarted = UnderlayRecovery()
        assertTrue(restarted.observe(cell, "", 10).rebind)
        assertTrue(restarted.rebound())
    }

    @Test
    fun overlappingWifiAndCellularCallbacksCannotPostponeRecovery() {
        val state = UnderlayRecovery()
        state.observe(wifi, "", 0)
        val switching = state.observe(cell, "", 10)
        assertTrue(switching.retire)
        assertFalse(switching.rebind)
        assertFalse(state.canRebind(10))
        repeat(140) { assertFalse(state.observe(cell, "", 10L + it).retire) }
        assertEquals(10, state.waitMs(150, 5_000))
        assertTrue(state.needsSample(160))
        assertTrue(state.observe(cell, "", 160).rebind)
        assertTrue(state.rebound())
        assertTrue(state.observe(cell.copy(handle = 22), "", 170).retire)
    }

    @Test
    fun failedRebindRetriesAtDeadlineWithoutSpinningOrRepeatedLossFacts() {
        val state = UnderlayRecovery()
        state.observe(wifi, "", 0)
        assertTrue(state.rebindFailed(10))
        assertFalse(state.canRebind(1_009))
        assertEquals(1, state.waitMs(1_009, 1_000))
        assertTrue(state.canRebind(1_010))
        assertFalse(state.rebindFailed(1_010))
        assertTrue(state.canRebind(2_010))
        assertTrue(state.rebound())
        assertEquals(5_000, state.waitMs(2_011, 5_000))
    }

    @Test
    fun selectedTunnelOrMissingCarrierCannotRestoreDirect() {
        val state = UnderlayRecovery()
        state.observe(wifi, "", 0)
        assertTrue(state.observe(wifi, "tunnel", 1).retire)
        assertFalse(state.rebound())
        assertFalse(state.observe(offline, "tunnel", 2).reportLoss)
        assertTrue(state.observe(cell, "tunnel", 3).rebind)
        assertFalse(state.rebound())
        for (status in listOf(NetworkChurnState.CAPTIVE_PORTAL_DETECTED, NetworkChurnState.AIRPLANE_MODE_ENGAGED)) {
            assertFalse(state.observe(cell.copy(state = status), "", 4).rebind)
            assertFalse(state.rebound())
        }
    }
}
