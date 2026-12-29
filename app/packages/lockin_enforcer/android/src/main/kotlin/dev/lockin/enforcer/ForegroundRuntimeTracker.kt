package dev.lockin.enforcer

import dev.lockin.proto.policy.v1.FlowAttempts
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.sync.v1.RuntimeState
import java.io.File

/**
 * Durable store for timed foreground and signal-triggered lockouts (`flow_id`,
 * optional `branch_id`, and `until_unix_ms`), serialized as [RuntimeState].
 */
internal class ForegroundLockoutStore(
    private val file: File? = null,
) {
    private val lock = Any()
    private val entries = ArrayList<Lockout>()
    private var loaded = false

    private fun ensureLoadedLocked() {
        if (loaded) return
        loaded = true
        val target = file ?: return
        if (!target.isFile) return
        runCatching {
            val state = RuntimeState.parseFrom(target.readBytes())
            entries.clear()
            entries.addAll(state.lockoutsList)
        }
    }

    private fun persistLocked() {
        val target = file ?: return
        runCatching {
            target.parentFile?.mkdirs()
            val tmp = File(target.parentFile, "${target.name}.tmp")
            val state = RuntimeState.newBuilder().addAllLockouts(entries).build()
            tmp.writeBytes(state.toByteArray())
            tmp.renameTo(target)
        }
    }

    fun active(nowUnixMs: Long): List<Lockout> = synchronized(lock) {
        ensureLoadedLocked()
        val before = entries.size
        entries.removeAll { it.untilUnixMs <= nowUnixMs }
        if (entries.size != before) persistLocked()
        ArrayList(entries)
    }

    fun record(lockouts: List<Lockout>, nowUnixMs: Long) {
        synchronized(lock) {
            if (lockouts.isEmpty()) return
            ensureLoadedLocked()
            var changed = false
            for (item in lockouts) {
                if (item.flowId.isEmpty() || item.untilUnixMs <= nowUnixMs) continue
                val idx = entries.indexOfFirst {
                    it.flowId == item.flowId && it.branchId == item.branchId
                }
                if (idx >= 0) {
                    if (item.untilUnixMs > entries[idx].untilUnixMs) {
                        entries[idx] = item
                        changed = true
                    }
                } else {
                    entries.add(item)
                    changed = true
                }
            }
            val pruned = entries.removeAll { it.untilUnixMs <= nowUnixMs }
            if (changed || pruned) persistLocked()
        }
    }
}

/**
 * Tracks continuous foreground use of the current package so `CooldownGate`
 * receives accurate `EvalContext.session_minutes` on Android.
 */
internal class ContinuousSessionTracker {
    private val lock = Any()
    private var currentPackage = ""
    private var sinceUnixMs = 0L

    fun observeAndMinutes(
        packageName: String,
        nowUnixMs: Long,
        hasActiveLockout: Boolean,
    ): Int = synchronized(lock) {
        if (packageName.isEmpty() || hasActiveLockout) {
            currentPackage = ""
            sinceUnixMs = 0L
            return 0
        }
        if (packageName != currentPackage || sinceUnixMs <= 0L || nowUnixMs < sinceUnixMs) {
            currentPackage = packageName
            sinceUnixMs = nowUnixMs
            return 0
        }
        return ((nowUnixMs - sinceUnixMs) / 60_000L).toInt().coerceAtLeast(0)
    }

    fun reset() = synchronized(lock) {
        currentPackage = ""
        sinceUnixMs = 0L
    }
}

/**
 * Tracks per-flow attempt counts so multi-step `ResponseLadder` (`from_attempt > 1`)
 * and `Repeat Attempts` blocks escalate across repeated foreground opens on Android.
 */
internal class FlowAttemptTracker {
    private val lock = Any()
    private val byFlow = LinkedHashMap<String, FlowAttempts>()
    private var lastEdgeKey = ""

    fun snapshot(): List<FlowAttempts> = synchronized(lock) {
        ArrayList(byFlow.values)
    }

    fun noteOutcome(
        packageName: String,
        flowId: String,
        triggered: Boolean,
        nowUnixMs: Long,
    ) {
        synchronized(lock) {
            if (!triggered || flowId.isEmpty()) {
                if (lastEdgeKey.startsWith("$packageName|")) {
                    lastEdgeKey = ""
                }
                return
            }
            val edgeKey = "$packageName|$flowId"
            if (edgeKey == lastEdgeKey) return
            lastEdgeKey = edgeKey
            val existing = byFlow[flowId]
            val nextCount = (existing?.count ?: 0) + 1
            val started = existing?.windowStartedUnixMs?.takeIf { it > 0L } ?: nowUnixMs
            byFlow[flowId] = FlowAttempts.newBuilder()
                .setFlowId(flowId)
                .setCount(nextCount)
                .setWindowStartedUnixMs(started)
                .build()
        }
    }
}
