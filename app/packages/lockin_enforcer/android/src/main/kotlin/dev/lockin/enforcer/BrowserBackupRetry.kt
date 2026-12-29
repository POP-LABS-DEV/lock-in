package dev.lockin.enforcer

internal const val BROWSER_NO_FRAME_FLOW_ID = "browser-no-frame"

/**
 * Bounded retry state for native browser backup screenshots.
 *
 * Opening or switching back to Firefox Mobile often hits either Android's 1-second
 * `takeScreenshot` rate limit (`ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT`) or a transient
 * black startup/transition frame before the extension WebSocket finishes reconnecting.
 * Retrying a bounded number of times avoids false instant fail-closed covers while still
 * failing closed on genuinely unreadable (`FLAG_SECURE`/hidden) pages.
 */
internal class BrowserBackupRetry(
    private val maxRetries: Int = DEFAULT_MAX_RETRIES,
) {
    private var packageName: String = ""
    private var attempts: Int = 0

    @Synchronized
    fun consumeBlackFrame(appId: String): Boolean {
        if (appId.isEmpty()) return false
        if (packageName != appId) {
            packageName = appId
            attempts = 0
        }
        if (attempts < maxRetries) {
            attempts += 1
            return true
        }
        resetLocked()
        return false
    }

    @Synchronized
    fun consumeFailure(appId: String, intervalShort: Boolean): Boolean {
        if (!intervalShort || appId.isEmpty()) {
            resetLocked()
            return false
        }
        return consumeBlackFrame(appId)
    }

    @Synchronized
    fun reset() {
        resetLocked()
    }

    private fun resetLocked() {
        packageName = ""
        attempts = 0
    }

    companion object {
        const val DEFAULT_MAX_RETRIES = 3

        fun shouldRecoverFailClosed(
            latchedPackage: String,
            latchedFlowId: String,
            readyPackage: String,
            canCaptureViewport: Boolean,
        ): Boolean =
            canCaptureViewport &&
                readyPackage.isNotEmpty() &&
                latchedPackage == readyPackage &&
                latchedFlowId == BROWSER_NO_FRAME_FLOW_ID
    }
}
