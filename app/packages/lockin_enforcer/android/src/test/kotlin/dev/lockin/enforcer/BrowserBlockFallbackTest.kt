package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserBlockFallbackTest {
    @Test
    fun deduplicatesWaitAndLatchesNativeCoverAfterTimeout() {
        val coordinator = BrowserBlockFallback()

        val (firstAction, token) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, firstAction)
        assertTrue(token > 0L)

        // Repeated accessibility ticks while waiting must not spawn duplicate waiters.
        val (secondAction, secondToken) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.AlreadyWaiting, secondAction)
        assertEquals(token, secondToken)

        // Timeout/failure transitions to latched native fallback.
        assertTrue(coordinator.onExtensionResult(FENIX, FLOW_A, token, redirected = false))
        assertTrue(coordinator.isFallbackNative(FENIX, FLOW_A))

        // Subsequent ticks keep the cover in `blocked` instead of tearing it down.
        val (thirdAction, _) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.NativeCover, thirdAction)
        val (fourthAction, _) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.NativeCover, fourthAction)
    }

    @Test
    fun extensionRedirectClearsWaitWithoutNativeFallback() {
        val coordinator = BrowserBlockFallback()

        val (action, token) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, action)

        assertFalse(coordinator.onExtensionResult(FENIX, FLOW_A, token, redirected = true))
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))

        val (nextAction, nextToken) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, nextAction)
        assertTrue(nextToken > token)
    }

    @Test
    fun outOfBandExtensionRedirectClearsLatchedFallback() {
        val coordinator = BrowserBlockFallback()

        val (_, token) = coordinator.onBlocked(FENIX, FLOW_A)
        assertTrue(coordinator.onExtensionResult(FENIX, FLOW_A, token, redirected = false))
        assertTrue(coordinator.isFallbackNative(FENIX, FLOW_A))

        assertTrue(coordinator.onExtensionRedirected(FENIX, FLOW_A))
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))
    }

    @Test
    fun leavingBrowserClearsFallbackAndIgnoresStaleTimeout() {
        val coordinator = BrowserBlockFallback()

        val (_, firstToken) = coordinator.onBlocked(FENIX, FLOW_A)
        // User leaves Firefox to launcher before the 3s timeout fires.
        coordinator.retainVisible(setOf("com.google.android.apps.nexuslauncher"), transientForeground = false)

        // Stale timeout from the earlier visit must not latch a phantom cover.
        assertFalse(coordinator.onExtensionResult(FENIX, FLOW_A, firstToken, redirected = false))
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))

        // Re-entering starts a fresh wait; the old token still cannot clobber the new wait.
        val (reenterAction, secondToken) = coordinator.onBlocked(FENIX, FLOW_A)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, reenterAction)
        assertFalse(coordinator.onExtensionResult(FENIX, FLOW_A, firstToken, redirected = false))
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))

        assertTrue(coordinator.onExtensionResult(FENIX, FLOW_A, secondToken, redirected = false))
        assertTrue(coordinator.isFallbackNative(FENIX, FLOW_A))
    }

    @Test
    fun transientSystemUiPreservesFallbackWhileAllowedClearsIt() {
        val coordinator = BrowserBlockFallback()

        val (_, token) = coordinator.onBlocked(FENIX, FLOW_A)
        assertTrue(coordinator.onExtensionResult(FENIX, FLOW_A, token, redirected = false))

        // Pulling down the notification shade must not drop the latched cover.
        coordinator.retainVisible(setOf("com.android.systemui"), transientForeground = true)
        assertTrue(coordinator.isFallbackNative(FENIX, FLOW_A))

        // Navigating to an allowed page clears the fallback immediately.
        coordinator.onAllowed(FENIX)
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))
    }

    @Test
    fun switchingToDifferentFlowStartsFreshExtensionWait() {
        val coordinator = BrowserBlockFallback()

        val (_, tokenA) = coordinator.onBlocked(FENIX, FLOW_A)
        assertTrue(coordinator.onExtensionResult(FENIX, FLOW_A, tokenA, redirected = false))
        assertEquals(BrowserBlockFallback.Action.NativeCover, coordinator.onBlocked(FENIX, FLOW_A).first)

        val (actionB, tokenB) = coordinator.onBlocked(FENIX, FLOW_B)
        assertEquals(BrowserBlockFallback.Action.WaitForExtension, actionB)
        assertTrue(tokenB > tokenA)
        assertFalse(coordinator.isFallbackNative(FENIX, FLOW_A))
    }

    private companion object {
        private const val FENIX = "org.mozilla.fenix"
        private const val FLOW_A = "rule-youtube"
        private const val FLOW_B = "rule-reddit"
    }
}
