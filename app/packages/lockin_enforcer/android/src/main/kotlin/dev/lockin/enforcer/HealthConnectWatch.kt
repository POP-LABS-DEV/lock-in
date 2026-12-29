package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ActiveCaloriesBurnedRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.NutritionRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.TotalCaloriesBurnedRecord
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import androidx.health.connect.client.units.Energy
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.power.extensionReferencedByEnabledRule
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.sync.v1.PolicyBundle
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlin.reflect.KClass
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicReference

/**
 * Reads Health Connect calories and workouts into the facts [WindowHit] evaluates.
 * A missing client or a denied read clears the facts so a fail-closed rule can block.
 * A later read error keeps the last good facts.
 */
object HealthConnectWatch {
    private const val TAG = "HealthConnect"
    private const val REFRESH_MS = 15 * 60 * 1000L
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val latest = AtomicReference<List<SignalValue>>(emptyList())

    val permissions: Set<String> = setOf(
        HealthPermission.getReadPermission(NutritionRecord::class),
        HealthPermission.getReadPermission(ActiveCaloriesBurnedRecord::class),
        HealthPermission.getReadPermission(TotalCaloriesBurnedRecord::class),
        HealthPermission.getReadPermission(ExerciseSessionRecord::class),
        HEALTH_BACKGROUND_READ,
    )

    fun current(): List<SignalValue> = latest.get()

    fun refresh(context: Context) {
        val app = context.applicationContext
        scope.launch { refreshNow(app) }
    }

    fun requestAccess(context: Context) {
        val intent = Intent(context, HealthConnectPermissionActivity::class.java)
            .setAction(HealthConnectPermissionActivity.REQUEST)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
    }

    private suspend fun refreshNow(context: Context) {
        val cpuStart = PowerLedger.safeThreadCpuNanos()
        val wallStart = System.nanoTime()
        try {
            val bundleBytes = try {
                PolicyBundleFile.read(context)
            } catch (error: Exception) {
                Log.w(TAG, "bundle was not read", error)
                ByteArray(0)
            }
            val installed = healthInstalled(bundleBytes)
            val parsedBundle = PolicyBundleFile.parseCached(bundleBytes)
            val idlePaused = LocalPowerPrefsStore.pauseIdleWatchers() &&
                parsedBundle != null &&
                !extensionReferencedByEnabledRule(parsedBundle, PowerIds.EXT_HEALTH_CONNECT)
            if (!installed || idlePaused ||
                HealthConnectClient.getSdkStatus(context) != HealthConnectClient.SDK_AVAILABLE
            ) {
                latest.set(emptyList())
                cancelBoundary(context)
                ForegroundEnforcer.reconsider()
                return
            }
            val client = HealthConnectClient.getOrCreate(context)
            val granted = try {
                client.permissionController.getGrantedPermissions()
            } catch (error: Exception) {
                Log.w(TAG, "permissions were not read", error)
                emptySet()
            }
            if (!granted.containsAll(permissions - HEALTH_BACKGROUND_READ)) {
                latest.set(emptyList())
                scheduleBoundary(context)
                ForegroundEnforcer.reconsider()
                return
            }
            try {
                val facts = readFacts(client)
                val at = System.currentTimeMillis()
                latest.set(facts.map { signal(it, at) })
                Log.i(TAG, "read ${facts.size} health facts")
            } catch (error: Exception) {
                Log.w(TAG, "health read failed", error)
            }
            scheduleBoundary(context)
            ForegroundEnforcer.reconsider()
        } finally {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_HEALTH_CONNECT,
                (PowerLedger.safeThreadCpuNanos() - cpuStart).coerceAtLeast(0L),
                ((System.nanoTime() - wallStart) / 1_000_000L).coerceAtLeast(0L),
                1L,
            )
        }
    }

    private suspend fun readFacts(client: HealthConnectClient): List<HealthFact> {
        val zone = ZoneId.systemDefault()
        val today = LocalDate.now(zone)
        val start = today.minusDays(29).atStartOfDay(zone).toInstant()
        val end = Instant.now().plusSeconds(60)
        val filter = TimeRangeFilter.between(start, end)
        val nutrition = readAll(client, NutritionRecord::class, filter)
        val active = readAll(client, ActiveCaloriesBurnedRecord::class, filter)
        val total = readAll(client, TotalCaloriesBurnedRecord::class, filter)
        val sessions = readAll(client, ExerciseSessionRecord::class, filter)
        val byDate = linkedMapOf<LocalDate, DailyKcal>()
        fun add(instant: Instant, nutritionKcal: Long = 0, activeKcal: Long = 0, totalKcal: Long = 0) {
            val date = instant.atZone(zone).toLocalDate()
            val current = byDate[date] ?: DailyKcal(date)
            byDate[date] = current.copy(
                nutrition = current.nutrition + nutritionKcal,
                active = current.active + activeKcal,
                total = current.total + totalKcal,
            )
        }
        for (row in nutrition) add(row.startTime, nutritionKcal = energyKcal(row.energy))
        for (row in active) add(row.startTime, activeKcal = energyKcal(row.energy))
        for (row in total) add(row.startTime, totalKcal = energyKcal(row.energy))
        val workouts = sessions.map { it.startTime.atZone(zone).toLocalDate() }
        return healthFacts(byDate.values.toList(), workouts, today)
    }

    private fun signal(fact: HealthFact, at: Long): SignalValue {
        return SignalValue.newBuilder()
            .setExtensionId(HEALTH_EXTENSION_ID)
            .setSignalId(fact.id)
            .setObservedAtUnixMs(at)
            .setValue(Value.newBuilder().setIntValue(fact.intValue).build())
            .build()
    }

    private fun scheduleBoundary(context: Context) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val now = System.currentTimeMillis()
        val zone = ZoneId.systemDefault()
        val midnight = LocalDate.now(zone).plusDays(1).atStartOfDay(zone).toInstant().toEpochMilli()
        val at = minOf(now + REFRESH_MS, midnight)
        val pending = boundaryIntent(context)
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
            1,
            Intent(context, HealthConnectBoundaryReceiver::class.java)
                .setAction(HealthConnectBoundaryReceiver.BOUNDARY),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}

private const val HEALTH_BACKGROUND_READ =
    "android.permission.health.READ_HEALTH_DATA_IN_BACKGROUND"

internal fun healthInstalled(bytes: ByteArray): Boolean {
    if (bytes.isEmpty()) return false
    val bundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        return false
    }
    return bundle.extensionsList.any { row ->
        row.enabled && row.hasManifest() && row.manifest.id == HEALTH_EXTENSION_ID
    }
}

private suspend fun <T : Record> readAll(
    client: HealthConnectClient,
    type: KClass<T>,
    filter: TimeRangeFilter,
): List<T> {
    val out = mutableListOf<T>()
    var token: String? = null
    do {
        val page = client.readRecords(
            ReadRecordsRequest(
                recordType = type,
                timeRangeFilter = filter,
                pageSize = 1000,
                pageToken = token,
            ),
        )
        out += page.records
        token = page.pageToken
    } while (!token.isNullOrEmpty())
    return out
}

private fun energyKcal(energy: Energy?): Long = kcal(energy?.inKilocalories ?: 0.0)
