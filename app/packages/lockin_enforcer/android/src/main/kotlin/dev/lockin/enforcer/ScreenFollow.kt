package dev.lockin.enforcer

import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.proto.policy.v1.DelayPause
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.Verdict

/**
 * A finished score names the package that was on screen when the shot was taken.
 * The overlay is a separate question, asked when the result is applied.
 */
internal data class ShotHold(
    val flowId: String,
    val lockoutUntilUnixMs: Long,
    val delayReadyUnixMs: Long,
) {
    fun locksOrWaits(): Boolean = lockoutUntilUnixMs > 0L || delayReadyUnixMs > 0L

    fun lockout(): Lockout? {
        if (lockoutUntilUnixMs <= 0L || flowId.isEmpty()) return null
        return Lockout.newBuilder()
            .setFlowId(flowId)
            .setUntilUnixMs(lockoutUntilUnixMs)
            .build()
    }

    fun pause(packageName: String): DelayPause? {
        if (delayReadyUnixMs <= 0L || flowId.isEmpty() || packageName.isEmpty()) return null
        return DelayPause.newBuilder()
            .setFlowId(flowId)
            .setReadyAtUnixMs(delayReadyUnixMs)
            .setTargetKey(packageName)
            .build()
    }
}

internal sealed interface ShotApply {
    data class Show(val token: Long) : ShotApply

    /** The captured package has left. [hold] is the ladder lockout or delay, when the flow has one. */
    data class Away(val packageName: String, val hold: ShotHold?) : ShotApply

    data object Keep : ShotApply

    data object Clear : ShotApply
}

internal object ScreenFollow {
    fun holdOf(verdict: ByteArray, flowId: String): ShotHold? {
        if (verdict.isEmpty()) return null
        val parsed = try {
            Verdict.parseFrom(verdict)
        } catch (_: InvalidProtocolBufferException) {
            return null
        }
        val delaySeconds = if (parsed.step.hasDelay()) parsed.step.delay.seconds else 0
        val ready = if (delaySeconds > 0) parsed.endsAtUnixMs else 0L
        val hold = ShotHold(flowId.ifEmpty { parsed.flowId }, parsed.lockoutUntilUnixMs, ready)
        return if (hold.locksOrWaits()) hold else null
    }

    fun apply(
        token: Long,
        activeToken: Long,
        capturedPackage: String,
        foregroundPackage: String,
        block: Boolean,
        hold: ShotHold?,
        blockToken: Long,
        visiblePackages: Set<String> = emptySet(),
    ): ShotApply {
        val capturedVisible = capturedPackage.isNotEmpty() && capturedPackage in visiblePackages
        if (
            block && token != activeToken &&
            (foregroundPackage == capturedPackage || capturedVisible)
        ) {
            return ShotApply.Keep
        }
        if (
            block && token == activeToken && capturedPackage.isNotEmpty() &&
            (foregroundPackage == capturedPackage || capturedVisible)
        ) {
            return ShotApply.Show(token)
        }
        if (block) {
            return ShotApply.Away(capturedPackage, hold?.takeIf { it.locksOrWaits() })
        }
        if (
            hold != null &&
            hold.locksOrWaits() &&
            capturedPackage.isNotEmpty() &&
            foregroundPackage != capturedPackage
        ) {
            return ShotApply.Away(capturedPackage, hold)
        }
        if (token < blockToken || token != activeToken) return ShotApply.Keep
        if (foregroundPackage.isEmpty()) return ShotApply.Keep
        return ShotApply.Clear
    }
}

/** Lockouts and delays recorded for the package a shot was taken from. */
internal class PackageHolds {
    private val rows = HashMap<String, ShotHold>()

    fun note(packageName: String, hold: ShotHold) {
        if (packageName.isEmpty() || !hold.locksOrWaits()) return
        synchronized(rows) {
            rows[packageName] = hold
        }
    }

    fun forPackage(packageName: String): ShotHold? = synchronized(rows) { rows[packageName] }
}

/** `lockout_minutes > 0` arrives as a lockout end in the future. Zero minutes has no ShotHold lockout. */
internal fun isTimedLockout(hold: ShotHold?, nowUnixMs: Long): Boolean =
    hold != null && hold.lockoutUntilUnixMs > nowUnixMs

/**
 * A confirmed leave must not plant the 20s pending ghost.
 * Until-closed reopens clean. A timed lockout stays in [PackageHolds], not pendingBlocks.
 */
internal fun shouldArmPendingAfterLeave(hold: ShotHold?, nowUnixMs: Long): Boolean {
    if (hold == null || hold.lockoutUntilUnixMs <= nowUnixMs) return false
    return false
}

/** Until-closed drops latch memory on leave. A live timed lockout keeps its hold record. */
internal fun shouldClearBlockedMemory(hold: ShotHold?, nowUnixMs: Long): Boolean =
    !isTimedLockout(hold, nowUnixMs)
