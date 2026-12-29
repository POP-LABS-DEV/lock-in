package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import dev.lockin.proto.night.v1.NightPlan
import java.io.File
import java.util.TimeZone

/**
 * The wind-down warning: one notification at lights-out minus the plan's wind-down
 * minutes. No block, and the block is not touched here. The plans come from the stored
 * bundle, so the enforcer owns the schedule and a save from the phone only refreshes it.
 */
internal object WindDownWarning {
    /** The policy core's sentinel for a plan with no wind-down. */
    const val NO_WIND_DOWN = Long.MIN_VALUE
    const val EXTRA_NIGHT_PLAN = "night_plan_id"
    private const val ACTION = "dev.lockin.enforcer.ALARM_TICK"
    private const val LEDGER = "wind-down-warned"
    private const val TAG = "LockinWindDown"

    /** Reads the saved plans and schedules or posts each one's warning. */
    fun sync(context: Context) {
        val app = context.applicationContext
        val plans = try {
            localPlans(app)
        } catch (error: Exception) {
            Log.i(TAG, "bundle was not read", error)
            return
        }
        val now = System.currentTimeMillis()
        val offset = TimeZone.getDefault().getOffset(now) / 60_000
        for (plan in plans) {
            if (plan.id.isEmpty()) continue
            val delay = delayOf(app, plan, now, offset)
            when (windDownStep(delay)) {
                WindDownStep.Schedule -> schedule(app, plan.id, now + delay)
                WindDownStep.Warn -> warn(app, plan, now + delay)
                WindDownStep.Nothing -> Unit
            }
        }
    }

    /** The tick this watch scheduled. [planId] is the night plan it was for. */
    fun onTick(context: Context, planId: String) {
        val app = context.applicationContext
        val plan = try {
            localPlans(app).find { it.id == planId }
        } catch (error: Exception) {
            Log.i(TAG, "bundle was not read", error)
            null
        } ?: return
        val now = System.currentTimeMillis()
        val delay = delayOf(app, plan, now, TimeZone.getDefault().getOffset(now) / 60_000)
        // The plan can change under a pending tick, so the moment is read again.
        if (windDownStep(delay) != WindDownStep.Warn) return
        warn(app, plan, now + delay)
    }

    private fun localPlans(context: Context): List<NightPlan> =
        uniffi.lockin_ffi.localNightPlans(deviceFiles(context).absolutePath)
            .map { NightPlan.parseFrom(it) }

    private fun delayOf(context: Context, plan: NightPlan, now: Long, offset: Int): Long =
        try {
            uniffi.lockin_ffi.scheduleWindDownWarning(plan.toByteArray(), now, offset)
        } catch (error: Exception) {
            Log.i(TAG, "schedule refused for ${plan.id}", error)
            NO_WIND_DOWN
        }

    private fun warn(context: Context, plan: NightPlan, dueUnixMs: Long) {
        val ledger = ledger(deviceFiles(context), plan.id)
        // One warning per night: a spent instant is never posted again.
        if (dueUnixMs <= warnedAt(ledger)) return
        noteWarned(ledger, dueUnixMs)
        post(context, plan)
    }

    private fun schedule(context: Context, planId: String, atUnixMs: Long) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val pending = tickIntent(context, planId)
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

    private fun tickIntent(context: Context, planId: String): PendingIntent {
        val intent = Intent(context, AlarmTickReceiver::class.java)
            .setAction(ACTION)
            .setData(Uri.parse("lockin://wind-down/$planId"))
            .putExtra(EXTRA_NIGHT_PLAN, planId)
        return PendingIntent.getBroadcast(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun post(context: Context, plan: NightPlan) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled()) return
        try {
            val channel = bedtimeChannel()
            LockinNotificationHub.post(
                context = context,
                source = "bedtime:${plan.id}",
                title = "Lock-In",
                detail = windDownText(plan.windDownMinutes),
                channelId = channel.id,
                channelName = channel.name,
                importance = channel.importance,
                priority = 15,
                smallIcon = android.R.drawable.ic_dialog_info,
            )
        } catch (error: Exception) {
            Log.e(TAG, "post failed", error)
        }
    }

    private fun ledger(files: File, planId: String): File = File(files, "$LEDGER-$planId")

    private fun warnedAt(ledger: File): Long =
        runCatching { ledger.readText().trim().toLong() }.getOrDefault(0L)

    private fun noteWarned(ledger: File, atUnixMs: Long) {
        runCatching { ledger.writeText(atUnixMs.toString()) }
    }
}

/** The bedtime channel: default importance, no sound. */
internal data class BedtimeChannel(val id: String, val name: String, val importance: Int)

internal fun bedtimeChannel(): BedtimeChannel =
    BedtimeChannel(
        id = "lockin_bedtime",
        name = "Lock-In bedtime",
        importance = NotificationManager.IMPORTANCE_DEFAULT,
    )

internal fun windDownText(minutes: Int): String = "Lights out in $minutes minutes"

/** What the watch does with one plan's delay from the policy core. */
internal enum class WindDownStep { Schedule, Warn, Nothing }

internal fun windDownStep(delay: Long): WindDownStep = when {
    delay == WindDownWarning.NO_WIND_DOWN -> WindDownStep.Nothing
    delay > 0 -> WindDownStep.Schedule
    else -> WindDownStep.Warn
}
