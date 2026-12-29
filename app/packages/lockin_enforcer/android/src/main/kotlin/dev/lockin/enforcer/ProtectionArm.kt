package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.util.Log
import dev.lockin.enforcer.install.BrowserHost
import uniffi.lockin_ffi.applyDueRearms
import uniffi.lockin_ffi.applyScheduledProtection

/** What to do with stored turn-on and auto-rearm timers. */
internal sealed interface ProtectionArmCommand {
    data class Arm(val atUnixMs: Long) : ProtectionArmCommand

    data object Apply : ProtectionArmCommand

    data object Cancel : ProtectionArmCommand
}

/**
 * Picks the earliest due or future wakeup across the scheduled general-protection
 * turn-on and any toggle auto-rearm timers.
 */
internal fun protectionArmCommand(
    activateAtUnixMs: Long,
    nowUnixMs: Long,
    protectionOn: Boolean,
    nextRearmAtUnixMs: Long = 0L,
): ProtectionArmCommand {
    val earliest = listOfNotNull(
        activateAtUnixMs.takeIf { !protectionOn && it > 0L },
        nextRearmAtUnixMs.takeIf { it > 0L },
    ).minOrNull() ?: return ProtectionArmCommand.Cancel
    if (nowUnixMs >= earliest) return ProtectionArmCommand.Apply
    return ProtectionArmCommand.Arm(earliest)
}

/** Re-reads stored turn-on and rearm timers, and arms, applies, or clears the alarm. */
fun syncProtectionArm(context: Context) {
    ProtectionArm.sync(context)
}

internal fun protectionArmHandles(action: String?): Boolean = when (action) {
    ProtectionArm.ACTION,
    Intent.ACTION_BOOT_COMPLETED,
    Intent.ACTION_LOCKED_BOOT_COMPLETED,
    Intent.ACTION_USER_UNLOCKED,
    Intent.ACTION_TIME_CHANGED,
    Intent.ACTION_TIMEZONE_CHANGED,
    Intent.ACTION_MY_PACKAGE_REPLACED,
    -> true
    else -> false
}

internal object ProtectionArm {
    const val ACTION = "dev.lockin.enforcer.PROTECTION_ARM"

    fun onReceive(context: Context, action: String?) {
        if (!protectionArmHandles(action)) return
        sync(context)
    }

    fun sync(context: Context) {
        val app = context.applicationContext
        val commitment = try {
            PolicyBundleFile.readParsed(app)?.commitment
        } catch (error: Exception) {
            Log.w(TAG, "bundle was not read", error)
            null
        }
        val on = commitment?.levelsList?.any { level ->
            level.id.isNotEmpty() && level.id == commitment.activeLevelId && level.rank > 0
        } == true
        val at = if (commitment != null && commitment.hasPendingActivation()) {
            commitment.pendingActivation.activateAtUnixMs
        } else {
            0L
        }
        val nextRearm = commitment
            ?.scheduledRearmsList
            ?.map { it.rearmAtUnixMs }
            ?.filter { it > 0L }
            ?.minOrNull()
            ?: 0L
        when (val command = protectionArmCommand(at, System.currentTimeMillis(), on, nextRearm)) {
            is ProtectionArmCommand.Arm -> arm(app, command.atUnixMs)
            ProtectionArmCommand.Apply -> applyOrRearm(app)
            ProtectionArmCommand.Cancel -> cancel(app)
        }
    }

    private fun applyOrRearm(context: Context) {
        val now = System.currentTimeMillis()
        val files = deviceFiles(context).absolutePath
        val outcome = try {
            val scheduled = applyScheduledProtection(files, now)
            val rearms = applyDueRearms(files, now)
            scheduled.raised to rearms
        } catch (error: Exception) {
            Log.w(TAG, "scheduled protection/rearm did not apply", error)
            arm(context, now + RETRY_MS)
            return
        }
        val (raised, rearms) = outcome
        if (raised || rearms.fired) {
            BrowserHost.publishPolicy(context)
            ContextWatch.refresh(context)
            ShieldHooks.apply?.apply(context)
            try {
                AlarmRegistrar.sync(context)
            } catch (error: Exception) {
                Log.w(TAG, "alarm sync after rearm failed", error)
            }
            try {
                WindDownWarning.sync(context)
            } catch (error: Exception) {
                Log.w(TAG, "wind-down sync after rearm failed", error)
            }
        }
        val commitment = runCatching { PolicyBundleFile.readParsed(context)?.commitment }.getOrNull()
        val on = commitment?.levelsList?.any { level ->
            level.id.isNotEmpty() && level.id == commitment.activeLevelId && level.rank > 0
        } == true
        val pendingAt = commitment?.takeIf { !on && it.hasPendingActivation() }
            ?.pendingActivation
            ?.activateAtUnixMs
            ?.takeIf { it > now }
        val nextRearm = rearms.nextRearmAtUnixMs.takeIf { it > now }
        val nextWake = listOfNotNull(pendingAt, nextRearm).minOrNull()
        if (nextWake != null) {
            arm(context, nextWake)
        } else {
            cancel(context)
        }
    }

    private fun arm(context: Context, atUnixMs: Long) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val pending = pending(context)
        try {
            if (manager.canScheduleExactAlarms()) {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atUnixMs, pending)
                return
            }
        } catch (_: SecurityException) {
            // Fall through to the inexact alarm.
        }
        manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atUnixMs, pending)
    }

    private fun cancel(context: Context) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        manager.cancel(pending(context))
    }

    private fun pending(context: Context): PendingIntent {
        val intent = Intent(context, ProtectionArmReceiver::class.java).setAction(ACTION)
        return PendingIntent.getBroadcast(
            context,
            REQUEST,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private const val TAG = "LockinProtectionArm"
    private const val REQUEST = 41
    private const val RETRY_MS = 60_000L
}
