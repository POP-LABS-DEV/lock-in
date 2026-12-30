package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.ForegroundServiceStartNotAllowedException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.util.Log
import dev.lockin.proto.alarm.v1.AlarmSync
import dev.lockin.proto.common.v1.Platform
import dev.lockin.proto.policy.v1.EvalContext
import uniffi.lockin_ffi.syncAlarms as rustSyncAlarms
import java.io.File
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Asks [syncAlarms] for the whole set, registers the next clocks, then plays.
 * The saved plan stays if exact alarms are blocked. The settings screen opens once.
 */
internal object AlarmRegistrar {
    private const val TAG = "LockinEnforcer"
    private val askedExact = AtomicBoolean(false)
    private val syncing = AtomicBoolean(false)
    private val pending = AtomicBoolean(false)
    private val lastForeground = AtomicReference("")

    fun noteForeground(context: Context, packageName: String) {
        val previous = lastForeground.getAndSet(packageName)
        if (previous == packageName) return
        sync(context)
    }

    /// Drops one plan's clock after an unlock-gated disarm.
    ///
    /// The disarm is already in the runtime, so the next [sync] schedules
    /// nothing for that plan and reports it in `cancelled_ids`. Cancelling here
    /// as well stops a clock that is still armed from firing in between.
    fun disarm(context: Context, planId: String) {
        if (planId.isEmpty()) return
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        AlarmClocks.cancel(manager, context, planId)
    }

    fun sync(context: Context, firedPlanId: String = "", deferRing: Boolean = false) {
        val store = storedBytes(context)
        val kept = AlarmClocks.onQuietFire(firedPlanId, store) {
            ForegroundEnforcer.reconsider()
        }
        if (!kept.contentEquals(store)) return
        if (!syncing.compareAndSet(false, true)) {
            pending.set(true)
            return
        }
        try {
            var spins = 0
            do {
                pending.set(false)
                spins += 1
                val app = context.applicationContext
                val now = System.currentTimeMillis()
                val offset = TimeZone.getDefault().getOffset(now) / 60_000
                val foreground = lastForeground.get()
                val usage = usageBytes(app, now, offset, foreground)
                ExternalCompanionWatch.prime(app)
                val encoded = rustSyncAlarms(
                    deviceFiles(app).absolutePath,
                    now,
                    offset,
                    foreground,
                    usage,
                    deferRing,
                )
                val result = AlarmSync.parseFrom(encoded)
                logSync(result)
                apply(app, result)
                if (result.playsCount > 0) play(app, result)
                // The wind-down warning is a clock like any other, so it rides this sync.
                WindDownWarning.sync(app)
            } while (pending.get() && spins < 3)
        } catch (error: Exception) {
            Log.w(TAG, "alarm sync failed", error)
        } finally {
            syncing.set(false)
        }
    }

    private fun storedBytes(context: Context): ByteArray {
        return try {
            val file = File(context.createDeviceProtectedStorageContext().filesDir, "policy_store.pb")
            if (!file.isFile) ByteArray(0) else file.readBytes()
        } catch (_: Exception) {
            ByteArray(0)
        }
    }

    private fun usageBytes(context: Context, now: Long, offset: Int, foreground: String): ByteArray {
        val builder = EvalContext.newBuilder()
            .setPlatform(Platform.PLATFORM_ANDROID)
        if (WindowHit.localDeviceId.isNotEmpty()) {
            builder.setDeviceId(WindowHit.localDeviceId)
        }
        try {
            val fill = UsageRuntime.host(context).fill(
                PolicyBundleFile.read(context),
                now,
                offset,
                foreground,
            )
            if (fill.usage.isNotEmpty()) builder.addAllUsage(fill.usage)
        } catch (_: Exception) {
        }
        val signals = SignalHub.current()
        if (signals.isNotEmpty()) builder.addAllSignals(signals)
        return builder.build().toByteArray()
    }

    fun apply(context: Context, result: AlarmSync) {
        val manager = context.getSystemService(AlarmManager::class.java)
        val commands = AlarmClocks.commands(result)
        for (planId in commands.cancels) {
            if (manager != null) AlarmClocks.cancel(manager, context, planId)
            if (planId != AlarmClocks.POLICY_WAKE) AlarmRingService.stop(context, planId)
        }
        if (manager == null || commands.sets.isEmpty()) return
        if (!manager.canScheduleExactAlarms()) {
            Log.w(TAG, "exact alarms denied")
            requestExact(context)
            return
        }
        for (set in commands.sets) {
            val pending = AlarmClocks.pending(context, set.planId, set.atUnixMs)
            try {
                if (set.kind == AlarmClocks.Kind.Audible) {
                    manager.setAlarmClock(AlarmManager.AlarmClockInfo(set.atUnixMs, null), pending)
                } else {
                    manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, set.atUnixMs, pending)
                }
            } catch (error: SecurityException) {
                Log.w(TAG, "exact alarm refused for ${set.planId}", error)
                requestExact(context)
            }
        }
    }

    private fun logSync(result: AlarmSync) {
        Log.i(
            TAG,
            "alarm sync plays=${result.playsCount} cancel=${result.cancelledIdsList.joinToString(",")}",
        )
        for (clock in result.clocksList) {
            val kind = if (clock.audible) "audible" else "quiet"
            Log.i(TAG, "alarm clock ${clock.planId} at=${clock.atUnixMs} $kind")
        }
        for (play in result.playsList) {
            Log.i(TAG, "alarm play ${play.planId}")
        }
    }

    private fun play(context: Context, result: AlarmSync) {
        try {
            AlarmRingService.start(context, result.playsList)
        } catch (error: ForegroundServiceStartNotAllowedException) {
            Log.w(TAG, "alarm ring not started", error)
        }
    }

    private fun requestExact(context: Context) {
        if (!askedExact.compareAndSet(false, true)) return
        val intent = Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM)
            .setData(Uri.parse("package:${context.packageName}"))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { context.startActivity(intent) }
    }
}
