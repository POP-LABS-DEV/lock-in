package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TorDormancyWatchTest {
    @Test
    fun screenOffWaitsThenDormantAndWakes() {
        val budget = TorSleepBudget(graceMs = 60_000)
        budget.screenOff(0, activeStreams = 0)
        assertEquals(TorSleep.ScreenOffIdle, budget.phase)
        assertFalse(budget.tick(30_000, activeStreams = 0))
        assertEquals(TorSleep.ScreenOffIdle, budget.phase)
        assertTrue(budget.tick(60_000, activeStreams = 0))
        assertEquals(TorSleep.Dormant, budget.phase)
        budget.wake()
        assertEquals(TorSleep.Active, budget.phase)
    }
}
