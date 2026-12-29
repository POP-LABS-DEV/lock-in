package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WindowEventGateTest {
    private val state = 32
    private val content = 2048

    @Test
    fun stateChangeLetsTheFollowingContentEventThrough() {
        val gate = WindowEventGate(state, content)
        assertTrue(gate.accept(state, 1_000))
        assertTrue(gate.accept(content, 1_050))
    }

    @Test
    fun laterContentEventsWaitOutTheGap() {
        val gate = WindowEventGate(state, content)
        assertTrue(gate.accept(content, 1_000))
        assertFalse(gate.accept(content, 1_100))
        assertTrue(gate.accept(content, 1_200))
    }

    @Test
    fun windowsChangedPassesImmediately() {
        val gate = WindowEventGate(state, content, 4194304)
        assertTrue(gate.accept(4194304, 1_000))
        assertTrue(gate.accept(4194304, 1_010))
    }

    @Test
    fun otherEventTypesAreIgnored() {
        val gate = WindowEventGate(state, content)
        assertFalse(gate.accept(1, 1_000))
    }
}
