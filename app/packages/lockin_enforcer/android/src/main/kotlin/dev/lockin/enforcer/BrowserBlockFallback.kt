package dev.lockin.enforcer

/**
 * Coordinates browser-extension page-block deferral vs. native cover fallback per browser package.
 *
 * When a browser window matches a flow that the connected extension can handle:
 * - The first tick returns [Action.WaitForExtension], launching ONE bounded waiter for `(appId, flowId)`.
 * - Subsequent ticks for the same `(appId, flowId)` while waiting return [Action.AlreadyWaiting]
 *   (preventing duplicate waiter threads and `pendingPageBlock` clobbering).
 * - If the waiter completes with `redirected = false` (failure or timeout), [onExtensionResult]
 *   transitions the package to native fallback. Every subsequent tick for `(appId, flowId)` then
 *   returns [Action.NativeCover] so `ForegroundEnforcer.apply()` keeps the overlay latched in
 *   `settle.covers` instead of tearing it down on the next accessibility event.
 * - If the extension later redirects (`redirected = true`), the browser is allowed on a subsequent
 *   tick, or the user leaves the browser for another real app/Home, the entry clears cleanly.
 */
internal class BrowserBlockFallback {
    sealed interface Action {
        /** Start a single off-thread wait for the extension to redirect `(appId, flowId)`. */
        data object WaitForExtension : Action

        /** An off-thread wait for `(appId, flowId)` is already in flight; do not spawn another. */
        data object AlreadyWaiting : Action

        /** Extension timed out or failed for `(appId, flowId)`; keep the native cover in `blocked`. */
        data object NativeCover : Action
    }

    private sealed interface State {
        data class Waiting(val flowId: String, val token: Long) : State
        data class FallbackNative(val flowId: String) : State
    }

    private val lock = Any()
    private var nextToken = 0L
    private val states = HashMap<String, State>()

    /**
     * Decide what to do for a blocked browser window `(appId, flowId)`.
     * Returns the action and, when [Action.WaitForExtension], the wait token to pass back into
     * [onExtensionResult].
     */
    fun onBlocked(appId: String, flowId: String): Pair<Action, Long> = synchronized(lock) {
        when (val current = states[appId]) {
            is State.FallbackNative -> {
                if (current.flowId == flowId) {
                    Action.NativeCover to 0L
                } else {
                    val token = ++nextToken
                    states[appId] = State.Waiting(flowId, token)
                    Action.WaitForExtension to token
                }
            }
            is State.Waiting -> {
                if (current.flowId == flowId) {
                    Action.AlreadyWaiting to current.token
                } else {
                    val token = ++nextToken
                    states[appId] = State.Waiting(flowId, token)
                    Action.WaitForExtension to token
                }
            }
            null -> {
                val token = ++nextToken
                states[appId] = State.Waiting(flowId, token)
                Action.WaitForExtension to token
            }
        }
    }

    /**
     * Record the result of the off-thread wait started with [token].
     * Returns `true` if this waiter is still current and transitioned to native fallback
     * (caller should immediately show native cover / re-evaluate).
     */
    fun onExtensionResult(appId: String, flowId: String, token: Long, redirected: Boolean): Boolean =
        synchronized(lock) {
            val current = states[appId]
            if (redirected) {
                if (current != null && flowIdOf(current) == flowId) {
                    states.remove(appId)
                }
                return false
            }
            if (current is State.Waiting && current.flowId == flowId && current.token == token) {
                states[appId] = State.FallbackNative(flowId)
                return true
            }
            false
        }

    /**
     * Called when the extension reports a successful page-block redirect out-of-band
     * (e.g. after native fallback was already latched). Returns `true` if a native fallback
     * or active wait was cleared.
     */
    fun onExtensionRedirected(appId: String, flowId: String): Boolean = synchronized(lock) {
        val current = states[appId] ?: return false
        if (flowId.isEmpty() || flowIdOf(current) == flowId) {
            states.remove(appId)
            return true
        }
        false
    }

    /** Clear state for a browser package whose window is now allowed. */
    fun onAllowed(appId: String) = synchronized(lock) {
        states.remove(appId)
        Unit
    }

    /**
     * Prune entries for browsers that are no longer visible, unless the foreground is a transient
     * system surface (e.g. notification shade) or Lock-In's own overlay over visible app windows.
     */
    fun retainVisible(visiblePackages: Set<String>, transientForeground: Boolean) {
        synchronized(lock) {
            if (transientForeground) return
            states.keys.retainAll(visiblePackages)
        }
    }

    fun isFallbackNative(appId: String, flowId: String): Boolean = synchronized(lock) {
        val current = states[appId]
        current is State.FallbackNative && current.flowId == flowId
    }

    fun clear() = synchronized(lock) {
        states.clear()
    }

    private fun flowIdOf(state: State): String = when (state) {
        is State.Waiting -> state.flowId
        is State.FallbackNative -> state.flowId
    }
}
