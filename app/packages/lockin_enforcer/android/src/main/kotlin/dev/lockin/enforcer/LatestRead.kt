package dev.lockin.enforcer

import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException

/**
 * One scheduled read and one replaceable input. Reserve the worker before enqueueing,
 * not inside the runnable: a busy accessibility tree must not accumulate empty jobs.
 * Yield to other work (screenshots, installs) between two reads.
 */
internal class LatestRead<T : Any>(
    private val executor: Executor,
    private val read: (T) -> Unit,
) {
    private var pending: T? = null
    private var scheduled = false
    private var closed = false

    @Synchronized
    fun offer(value: T, replace: (T) -> Boolean = { true }) {
        if (closed) return
        val previous = pending
        if (previous == null || replace(previous)) pending = value
        if (!scheduled) schedule()
    }

    @Synchronized
    fun close() {
        closed = true
        pending = null
    }

    private fun schedule() {
        scheduled = true
        try {
            executor.execute {
                val next = synchronized(this) { pending.also { pending = null } }
                try {
                    if (next != null) read(next)
                } finally {
                    synchronized(this) {
                        if (pending != null) schedule() else scheduled = false
                    }
                }
            }
        } catch (_: RejectedExecutionException) {
            // The owning service can be unbound at any point during an offer.
            close()
        }
    }
}
