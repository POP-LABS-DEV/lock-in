package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.util.Log
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.power.extensionReferencedByEnabledRule
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.sync.v1.PolicyBundle
import dev.lockin.wear.HrFrame
import dev.lockin.wear.HrSample
import dev.lockin.wear.WearLink
import dev.lockin.wear.WearLinkHost
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Turns Wear OS heart-rate frames into the facts [WindowHit] evaluates.
 * The raw sample buffer stays on the phone. A missing watch or a quiet hour
 * clears the facts so a fail-closed rule can block.
 */
object WearableWatch {
    private const val TAG = "Wearable"
    private const val REFRESH_MS = 60_000L
    private const val IDLE_REFRESH_MS = 15L * 60_000L
    private const val FILE_NAME = "wearable-hr.txt"
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val gate = Mutex()
    private val latest = AtomicReference<List<SignalValue>>(emptyList())

    fun current(): List<SignalValue> = latest.get()

    fun refresh(context: Context) {
        val app = context.applicationContext
        scope.launch { recompute(app, sample = null, linkedOverride = null, ping = true) }
    }

    fun stop(context: Context) {
        val app = context.applicationContext
        scope.launch {
            gate.withLock {
                latest.set(emptyList())
                app.deleteFile(FILE_NAME)
                cancelBoundary(app)
            }
            ping(start = false)
            app.stopService(Intent(app, WearableHrService::class.java))
            ForegroundEnforcer.reconsider()
        }
    }

    fun onSample(context: Context, sample: HrSample) {
        if (sample.status != HrFrame.STATUS_OK || sample.bpm !in 1..250) return
        val app = context.applicationContext
        scope.launch { recompute(app, sample = sample, linkedOverride = true, ping = false) }
    }

    private suspend fun recompute(
        context: Context,
        sample: HrSample?,
        linkedOverride: Boolean?,
        ping: Boolean,
    ) {
        val cpuStart = PowerLedger.safeThreadCpuNanos()
        val wallStart = System.nanoTime()
        try {
            val bundleBytes = try {
                PolicyBundleFile.read(context)
            } catch (error: Exception) {
                Log.w(TAG, "bundle was not read", error)
                ByteArray(0)
            }
            val installed = wearableInstalled(bundleBytes)
            val parsed = PolicyBundleFile.parseCached(bundleBytes)
            val idlePaused = LocalPowerPrefsStore.pauseIdleWatchers() &&
                parsed != null &&
                !extensionReferencedByEnabledRule(parsed, PowerIds.EXT_WEARABLE)
            if (!installed || idlePaused) {
                gate.withLock {
                    latest.set(emptyList())
                    cancelBoundary(context)
                }
                if (!installed && ping) ping(start = false)
                ForegroundEnforcer.reconsider()
                return
            }
            val now = System.currentTimeMillis()
            val linked = gate.withLock {
                if (sample != null && sample.unixMs <= now + 120_000L) {
                    writePoints(context, readPoints(context) + HrPoint(sample.unixMs, sample.bpm), now)
                } else {
                    writePoints(context, readPoints(context), now)
                }
                val points = readPoints(context)
                val connected = linkedOverride ?: watchLinked(context)
                latest.set(wearableFacts(points, now, connected).map { signal(it, now) })
                scheduleBoundary(context, activeWatch = connected || points.isNotEmpty())
                connected
            }
            if (ping) ping(start = true)
            Log.i(TAG, "wearable facts linked=$linked")
            ForegroundEnforcer.reconsider()
        } finally {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_WEARABLE,
                (PowerLedger.safeThreadCpuNanos() - cpuStart).coerceAtLeast(0L),
                ((System.nanoTime() - wallStart) / 1_000_000L).coerceAtLeast(0L),
                1L,
            )
        }
    }

    private fun signal(fact: WearableFact, at: Long): SignalValue {
        val value = Value.newBuilder()
        if (fact.boolValue != null) {
            value.setBoolValue(fact.boolValue)
        } else {
            value.setIntValue(fact.intValue)
        }
        return SignalValue.newBuilder()
            .setExtensionId(WEARABLE_EXTENSION_ID)
            .setSignalId(fact.id)
            .setObservedAtUnixMs(at)
            .setValue(value.build())
            .build()
    }

    private fun watchLinked(context: Context): Boolean {
        WearLinkHost.start(context)
        try {
            context.startService(Intent(context, WearableHrService::class.java))
        } catch (error: Exception) {
            Log.w(TAG, "watch listener did not start", error)
        }
        return WearLinkHost.connected()
    }

    private fun ping(start: Boolean) {
        WearLinkHost.send(if (start) WearLink.KIND_START else WearLink.KIND_STOP)
        if (!start) WearLinkHost.stop()
    }

    private fun readPoints(context: Context): List<HrPoint> {
        val file = context.getFileStreamPath(FILE_NAME)
        if (!file.exists()) return emptyList()
        return file.readLines().mapNotNull { line ->
            val parts = line.split(' ')
            if (parts.size != 2) return@mapNotNull null
            val at = parts[0].toLongOrNull() ?: return@mapNotNull null
            val bpm = parts[1].toIntOrNull() ?: return@mapNotNull null
            HrPoint(at, bpm)
        }
    }

    private fun writePoints(context: Context, points: List<HrPoint>, now: Long) {
        val kept = points.filter { point ->
            point.bpm in 1..250 &&
                point.unixMs <= now + 120_000L &&
                now - point.unixMs <= WEARABLE_WINDOW_60_MS
        }
        context.openFileOutput(FILE_NAME, Context.MODE_PRIVATE).bufferedWriter().use { writer ->
            for (point in kept) {
                writer.write("${point.unixMs} ${point.bpm}")
                writer.newLine()
            }
        }
    }

    private fun scheduleBoundary(context: Context, activeWatch: Boolean) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val delayMs = if (activeWatch) REFRESH_MS else IDLE_REFRESH_MS
        val at = System.currentTimeMillis() + delayMs
        val pending = boundaryIntent(context)
        if (!activeWatch) {
            // Avoid waking the CPU from Deep Doze every 60s when no watch is connected.
            manager.set(AlarmManager.RTC, at, pending)
            return
        }
        try {
            if (manager.canScheduleExactAlarms()) {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pending)
                return
            }
        } catch (_: SecurityException) {
            // Fall through to the inexact alarm.
        }
        manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pending)
    }

    private fun cancelBoundary(context: Context) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        manager.cancel(boundaryIntent(context))
    }

    private fun boundaryIntent(context: Context): PendingIntent {
        return PendingIntent.getBroadcast(
            context,
            2,
            Intent(context, WearableBoundaryReceiver::class.java)
                .setAction(WearableBoundaryReceiver.BOUNDARY),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}

internal fun wearableInstalled(bytes: ByteArray): Boolean {
    if (bytes.isEmpty()) return false
    val bundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        return false
    }
    return bundle.extensionsList.any { row ->
        row.enabled && row.hasManifest() && row.manifest.id == WEARABLE_EXTENSION_ID
    }
}
