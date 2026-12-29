package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserBackupRetryTest {
    @Test
    fun transientBlackFramesRetryBoundedTimesThenFailClosed() {
        val retry = BrowserBackupRetry(maxRetries = 3)
        assertTrue(retry.consumeBlackFrame(FENIX))
        assertTrue(retry.consumeBlackFrame(FENIX))
        assertTrue(retry.consumeBlackFrame(FENIX))
        // Fourth consecutive black frame exhausts retries and fails closed.
        assertFalse(retry.consumeBlackFrame(FENIX))
    }

    @Test
    fun intervalShortErrorRetriesBoundedTimesWhileOtherErrorsFailImmediately() {
        val retry = BrowserBackupRetry(maxRetries = 2)
        assertTrue(retry.consumeFailure(FENIX, intervalShort = true))
        assertTrue(retry.consumeFailure(FENIX, intervalShort = true))
        assertFalse(retry.consumeFailure(FENIX, intervalShort = true))

        assertFalse(retry.consumeFailure(FENIX, intervalShort = false))
    }

    @Test
    fun packageSwitchAndResetClearRetryBudget() {
        val retry = BrowserBackupRetry(maxRetries = 2)
        assertTrue(retry.consumeBlackFrame(FENIX))
        assertTrue(retry.consumeBlackFrame(FENIX))
        // Switching package resets budget for the new browser.
        assertTrue(retry.consumeBlackFrame("org.mozilla.firefox"))
        retry.reset()
        assertTrue(retry.consumeBlackFrame(FENIX))
    }

    @Test
    fun viewportReadyRecoversOnlyMatchingFailClosedLatch() {
        assertTrue(
            BrowserBackupRetry.shouldRecoverFailClosed(
                latchedPackage = FENIX,
                latchedFlowId = BROWSER_NO_FRAME_FLOW_ID,
                readyPackage = FENIX,
                canCaptureViewport = true,
            ),
        )
        // Never unlatch a real adult/policy rule block when viewport reconnects.
        assertFalse(
            BrowserBackupRetry.shouldRecoverFailClosed(
                latchedPackage = FENIX,
                latchedFlowId = "adult-screen-watch",
                readyPackage = FENIX,
                canCaptureViewport = true,
            ),
        )
        assertFalse(
            BrowserBackupRetry.shouldRecoverFailClosed(
                latchedPackage = FENIX,
                latchedFlowId = BROWSER_NO_FRAME_FLOW_ID,
                readyPackage = FENIX,
                canCaptureViewport = false,
            ),
        )
        assertFalse(
            BrowserBackupRetry.shouldRecoverFailClosed(
                latchedPackage = "com.discord",
                latchedFlowId = BROWSER_NO_FRAME_FLOW_ID,
                readyPackage = FENIX,
                canCaptureViewport = true,
            ),
        )
    }

    private companion object {
        const val FENIX = "org.mozilla.fenix"
    }
}
