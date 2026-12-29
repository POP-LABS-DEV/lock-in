package chrisalexanderpop.lockin.app.vpn

import java.util.concurrent.ConcurrentHashMap

/** Generations whose teardown was requested. Each worker reads its own id. */
internal class ClosingGenerations {
    private val pending = ConcurrentHashMap.newKeySet<Long>()

    fun ask(generation: Long) {
        if (generation != 0L) pending.add(generation)
    }

    fun contains(generation: Long): Boolean = pending.contains(generation)

    fun take(generation: Long): Boolean = pending.remove(generation)
}

/**
 * The generation passed into one worker at start.
 * The thread keeps this object. A later start does not change it.
 */
internal class WorkerStart(val generation: Long)

internal fun startWorker(generation: Long): WorkerStart = WorkerStart(generation)

/** Stop returns immediately. The service thread does not join the worker. */
internal fun stopJoinsWorker(): Boolean = false

/** Kernel tun queue length observed on the phone. */
internal const val TUN_KERNEL_QLEN = 500

/** One pump loop may empty a full tun queue. */
internal const val TUN_DRAIN_MAX = 512

/**
 * A pending tun swap must happen before the next read. A leak-defense wake
 * must not skip draining app packets.
 */
internal fun skipTunDrain(reconfigureRequested: Boolean): Boolean = reconfigureRequested

internal data class ShutdownSignal(
    val accept: Boolean,
    val markAbsent: Boolean,
    val clearGeneration: Boolean,
)

/** Shutdown may accept this generation. It does not clear it or mark the snapshot absent. */
internal fun planShutdown(generation: Long, liveGeneration: Long): ShutdownSignal {
    val accept = generation != 0L && generation == liveGeneration
    return ShutdownSignal(accept = accept, markAbsent = false, clearGeneration = false)
}

internal enum class WorkerStop {
    Teardown,
    Failed,
    Ended,
}

internal data class WorkerExitPlan(
    val factKind: String?,
    val generation: Long,
    val markServiceDown: Boolean,
    val clearGeneration: Boolean,
    val stopService: Boolean,
    val note: String?,
)

/**
 * What to publish after this worker's own resources have stopped.
 * The fact generation is the one the worker was started with.
 * A newer live capture is left up. An unconfirmed teardown stays in place.
 */
/**
 * Whether a foreground, bind, or protect step may claim carrier readiness.
 * Logging and continuing is not readiness.
 */
internal data class CarrierReady(
    val ok: Boolean,
    val note: String,
)

/** [VpnService.startForeground] must succeed before the loop claims a live capture. */
internal fun foregroundReady(started: Boolean): CarrierReady = if (started) {
    CarrierReady(ok = true, note = "")
} else {
    CarrierReady(ok = false, note = NOTE_NO_FOREGROUND)
}

/** The upstream [DatagramChannel] must bind before protect. */
internal fun bindReady(bound: Boolean): CarrierReady = if (bound) {
    CarrierReady(ok = true, note = "")
} else {
    CarrierReady(ok = false, note = NOTE_NO_BIND)
}

/** [VpnService.protect] must succeed before capture_up or VpnStatus.running. */
internal fun protectReady(protected: Boolean): CarrierReady = if (protected) {
    CarrierReady(ok = true, note = "")
} else {
    CarrierReady(ok = false, note = NOTE_NO_PROTECT)
}

internal const val NOTE_NO_FOREGROUND =
    "Android did not start the VPN foreground service."
internal const val NOTE_NO_BIND = "The upstream socket did not bind."
internal const val NOTE_NO_PROTECT = "The upstream socket was not protected from the VPN."

internal fun planWorkerExit(
    workerGeneration: Long,
    liveGeneration: Long,
    stop: WorkerStop,
    resourcesStopped: Boolean,
    factConfirmed: Boolean,
    failureName: String,
): WorkerExitPlan {
    val newer = liveGeneration != 0L && liveGeneration != workerGeneration
    val ownSlot = workerGeneration != 0L && !newer
    val factKind = when (stop) {
        WorkerStop.Teardown -> "teardown_finished"
        WorkerStop.Failed -> "capture_gone"
        WorkerStop.Ended -> null
    }
    val note = when {
        stop == WorkerStop.Failed && ownSlot && failureName.isNotEmpty() ->
            "The VPN stopped: $failureName."
        stop == WorkerStop.Teardown && !factConfirmed && ownSlot ->
            "The VPN teardown was not confirmed."
        else -> null
    }
    val markServiceDown = when (stop) {
        WorkerStop.Teardown -> resourcesStopped && factConfirmed && ownSlot
        WorkerStop.Failed -> resourcesStopped && ownSlot
        WorkerStop.Ended -> false
    }
    val clearGeneration =
        stop == WorkerStop.Teardown && markServiceDown && liveGeneration == workerGeneration
    return WorkerExitPlan(
        factKind = factKind,
        generation = workerGeneration,
        markServiceDown = markServiceDown,
        clearGeneration = clearGeneration,
        stopService = markServiceDown,
        note = note,
    )
}
