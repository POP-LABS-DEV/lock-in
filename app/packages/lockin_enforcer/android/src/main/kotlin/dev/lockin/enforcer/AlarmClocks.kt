package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import dev.lockin.proto.alarm.v1.AlarmSync

/**
 * Pure map from an [AlarmSync] onto alarm-clock identities.
 * The same receiver, action, and data URI replace a trigger.
 * Cancel only the ids in [AlarmSync.getCancelledIdsList].
 */
internal object AlarmClocks {
    const val ACTION = "dev.lockin.enforcer.ALARM_TICK"
    const val EXTRA_PLAN_ID = "plan_id"
    const val EXTRA_AT = "at_unix_ms"
    const val POLICY_WAKE = "policy-wake"

    /** A delivery this late is a clock jump, not the alarm reaching its minute. */
    const val STALE_RING_MS = 120_000L
    const val PENDING_FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE

    enum class Kind { Audible, Quiet }

    data class Set(
        val planId: String,
        val atUnixMs: Long,
        val kind: Kind,
        val action: String,
        val dataUri: String,
    )

    data class Commands(
        val sets: List<Set>,
        val cancels: List<String>,
    )

    fun dataUri(planId: String): String = "lockin://alarm/$planId"

    fun commands(sync: AlarmSync): Commands {
        val sets = sync.clocksList.mapNotNull { clock ->
            if (clock.planId.isEmpty() || clock.atUnixMs <= 0L) return@mapNotNull null
            Set(
                planId = clock.planId,
                atUnixMs = clock.atUnixMs,
                kind = if (clock.audible) Kind.Audible else Kind.Quiet,
                action = ACTION,
                dataUri = dataUri(clock.planId),
            )
        }
        return Commands(sets = sets, cancels = sync.cancelledIdsList.toList())
    }

    fun pending(context: Context, planId: String, atUnixMs: Long = 0L): PendingIntent {
        val intent = Intent(context, AlarmTickReceiver::class.java)
            .setAction(ACTION)
            .setData(Uri.parse(dataUri(planId)))
            .putExtra(EXTRA_PLAN_ID, planId)
        if (atUnixMs > 0L) intent.putExtra(EXTRA_AT, atUnixMs)
        return PendingIntent.getBroadcast(context, 0, intent, PENDING_FLAGS)
    }

    /**
     * Boot, a clock change, and a package update reschedule. They do not play.
     * An alarm tick plays unless its scheduled minute is already stale.
     */
    fun defersRing(action: String?, atUnixMs: Long, nowUnixMs: Long): Boolean {
        if (action == Intent.ACTION_BOOT_COMPLETED ||
            action == Intent.ACTION_LOCKED_BOOT_COMPLETED ||
            action == Intent.ACTION_TIME_CHANGED ||
            action == Intent.ACTION_TIMEZONE_CHANGED ||
            action == Intent.ACTION_MY_PACKAGE_REPLACED
        ) {
            return true
        }
        return atUnixMs > 0L && nowUnixMs > atUnixMs + STALE_RING_MS
    }

    fun cancel(manager: AlarmManager, context: Context, planId: String) {
        manager.cancel(pending(context, planId))
    }

    /**
     * A policy-wake fire asks for one foreground evaluation. Companion and night
     * ids do not. The store bytes are returned as given and are not written.
     */
    fun onQuietFire(planId: String, store: ByteArray, requestEvaluation: () -> Unit): ByteArray {
        if (planId == POLICY_WAKE) {
            requestEvaluation()
        }
        return store
    }
}
