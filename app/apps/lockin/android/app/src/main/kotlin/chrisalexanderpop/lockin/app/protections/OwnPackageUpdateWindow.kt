package chrisalexanderpop.lockin.app.protections

/**
 * Brief Device Owner window that clears [UserRestrictionKeys.freezeInstalls] so
 * Lock-In can update itself (adb install / PackageInstaller) while Hold new
 * installs stays on in policy. Android has no per-package exception for
 * `no_install_apps`, so this is the only way to sideload an update without a
 * level-edit grant.
 *
 * [applyHighValueProtections] treats freeze as off while [isOpen] is true, so a
 * shield reapply mid-window does not slam the door. After the window ends, the
 * next apply puts the three keys back. A successful update restarts the process
 * and [chrisalexanderpop.lockin.app.wiring.VerticalWiring.start] reapplies them.
 */
object OwnPackageUpdateWindow {
    /** Default open length for `just app install`. */
    const val DEFAULT_DURATION_MS: Long = 120_000L

    // Only expiry is durable. Never resurrect an authorization on process start.
    internal class Lease(val untilUnixMs: Long, val expired: () -> Boolean)

    private val leases = mutableListOf<Lease>()

    @Synchronized
    fun isOpen(nowUnixMs: Long): Boolean {
        leases.removeAll { nowUnixMs >= it.untilUnixMs || it.expired() }
        return leases.isNotEmpty()
    }

    @Synchronized
    fun endsAtUnixMs(): Long = leases.maxOfOrNull { it.untilUnixMs } ?: 0L

    /**
     * Clears freeze-install restrictions and keeps them clear until [nowUnixMs]
     * plus [durationMs] (extends an already-open window if that ends later).
     * Arm the independent wakeup before clearing even one key. Each opener
     * owns only its own lease, including a failed in-app install.
     */
    @Synchronized
    internal fun open(
        port: DevicePolicyPort,
        nowUnixMs: Long,
        durationMs: Long,
        elapsedMs: () -> Long,
        schedule: (Long) -> Unit,
    ): Lease {
        val duration = durationMs.coerceIn(1_000L, 5 * 60_000L)
        val deadline = elapsedMs() + duration
        val lease = Lease(nowUnixMs + duration) { elapsedMs() >= deadline }
        val active = UserRestrictionKeys.freezeInstalls.filter(port::hasUserRestriction)
        schedule(deadline)
        try {
            active.forEach(port::clearUserRestriction)
            check(!lease.expired()) { "Update authorization expired" }
        } catch (error: Exception) {
            active.forEach { key ->
                runCatching { port.addUserRestriction(key) }.onFailure(error::addSuppressed)
            }
            throw error
        }
        leases += lease
        return lease
    }

    /** A delayed alarm or failed installer cannot end another live window. */
    internal fun restoreIfDue(nowUnixMs: Long, cancel: Lease? = null, restore: () -> Unit) {
        synchronized(this) {
            if (cancel != null) leases.remove(cancel)
            if (isOpen(nowUnixMs)) return
        }
        restore()
    }

    @Synchronized
    internal fun close() = leases.clear()
}
