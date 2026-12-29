package chrisalexanderpop.lockin.app.vpn

import chrisalexanderpop.lockin.app.vpn.LockdownWatch.NetworkChurnState

/** Snapshot of the physical network, never the VPN's own network. */
internal data class Underlay(
    val handle: Long?,
    val state: NetworkChurnState,
    val validated: Boolean,
) {
    val connected: Boolean
        get() = state == NetworkChurnState.CONNECTED_WIFI || state == NetworkChurnState.CONNECTED_CELL
}

/**
 * TUN-thread only. A callback is a reason to sample Android, not proof that
 * the current network was lost. Ignore changes to a standby network.
 */
internal class UnderlayRecovery {
    private var current: Underlay? = null
    private var tunnel: String? = null
    private var settleUntil = 0L
    private var retryAt = 0L
    private var failed = false

    data class Change(val retire: Boolean, val rebind: Boolean, val reportLoss: Boolean)

    fun observe(next: Underlay, tunnelId: String, now: Long): Change {
        val previous = current
        val switched = tunnel != tunnelId
        val changed = switched || previous == null || previous.handle != next.handle || previous.state != next.state
        if (changed) {
            retryAt = 0
            settleUntil = if (previous?.connected == true && next.connected && previous.handle != next.handle) {
                now + SETTLE_MS
            } else {
                0
            }
        }
        if (switched) failed = false
        val settled = settleUntil != 0L && now >= settleUntil
        if (settled) settleUntil = 0
        current = next
        tunnel = tunnelId
        val gainedValidation = previous?.validated != true && next.validated
        val rebind = available && (changed || settled || gainedValidation)
        return Change(
            retire = previous != null && changed,
            rebind = rebind,
            reportLoss = !next.connected && markFailed(),
        )
    }

    val available: Boolean get() = current?.connected == true && settleUntil == 0L

    fun settling(): Boolean = settleUntil != 0L

    fun needsSample(now: Long): Boolean = settling() && now >= settleUntil

    fun canRebind(now: Long): Boolean = available && now >= retryAt

    /** One failed app dial is not evidence that the route is broken. */
    fun rebindFailed(now: Long): Boolean {
        retryAt = now + RETRY_MS
        return markFailed()
    }

    private fun markFailed(): Boolean {
        if (tunnel != "" || failed) return false
        failed = true
        return true
    }

    /** Only a fresh protected socket on validated Direct can clear stale loss. */
    fun rebound(): Boolean {
        retryAt = 0
        if (!available || tunnel != "" || current?.validated != true) return false
        failed = false
        return true
    }

    fun waitMs(now: Long, idle: Int): Int {
        val deadline = if (settling()) settleUntil else retryAt
        if (deadline == 0L) return idle
        return (deadline - now).coerceIn(0L, idle.toLong()).toInt()
    }

    private companion object {
        const val SETTLE_MS = 150L
        const val RETRY_MS = 1_000L
    }
}
