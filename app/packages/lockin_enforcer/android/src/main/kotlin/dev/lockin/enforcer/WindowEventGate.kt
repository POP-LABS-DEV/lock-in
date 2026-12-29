package dev.lockin.enforcer

/**
 * Window state always goes through. The next content event does too, because the state
 * callback often runs before the view ids are in the tree. Later content events are spaced out.
 */
class WindowEventGate(
    private val stateChanged: Int,
    private val contentChanged: Int,
    private val windowsChanged: Int = -1,
) {
    private var awaitingContent = false
    private var lastOfferMs = 0L

    fun accept(eventType: Int, nowMs: Long): Boolean {
        if (windowsChanged != -1 && eventType == windowsChanged) {
            lastOfferMs = nowMs
            return true
        }
        val state = eventType == stateChanged
        val content = eventType == contentChanged
        if (!state && !content) return false
        if (state) {
            awaitingContent = true
            lastOfferMs = nowMs
            return true
        }
        if (!awaitingContent && nowMs - lastOfferMs < CONTENT_GAP_MS) return false
        awaitingContent = false
        lastOfferMs = nowMs
        return true
    }

    private companion object {
        const val CONTENT_GAP_MS = 200L
    }
}
