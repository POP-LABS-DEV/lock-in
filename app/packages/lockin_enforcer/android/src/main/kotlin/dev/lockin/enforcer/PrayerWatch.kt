package dev.lockin.enforcer

import android.app.AlarmManager
import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.power.extensionReferencedByEnabledRule
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.sync.v1.PolicyBundle
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Reads Lychnikon's completion provider and keeps the facts [WindowHit] evaluates.
 * The extension does not decide a block. A missing snapshot drops the live flags
 * and leaves the stored day counts.
 */
object PrayerWatch {
    private const val TAG = "LychnikonPrayer"
    private const val FILE = "prayer-facts.txt"
    private val uri: Uri by lazy {
        Uri.parse("content://com.chrisalexanderpop.lychnikon.completion/state")
    }
    private val io = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "prayer-facts")
    }
    private val started = AtomicBoolean(false)
    private val hasSnapshot = AtomicBoolean(false)
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private var appContext: Context? = null

    /** Flutter registers this so a real done-flag change posts shared facts immediately. */
    var onDoneFlagsChanged: (() -> Unit)? = null

    fun current(): List<SignalValue> = latest.get()

    /**
     * Loads prayer facts before an alarm sync. A live provider wins. The same
     * day's memory is used when Lychnikon is not up yet, so a finished morning
     * does not look unfinished at boot.
     */
    fun prime(context: Context) {
        if (latest.get().any { it.signalId.endsWith("_done") }) return
        val app = context.applicationContext
        val bundle = runCatching { PolicyBundleFile.read(app) }.getOrDefault(ByteArray(0))
        if (!prayerInstalled(bundle)) return
        if (currentOrQuery(app).isNotEmpty()) return
        val now = ZonedDateTime.now()
        val minute = now.hour * 60 + now.minute
        val facts = rememberedPrayerFacts(load(app), now.toLocalDate(), minute, dayStartsMinute(app))
        if (facts.none { it.boolValue != null }) return
        latest.set(facts.map { signal(it, now.toInstant().toEpochMilli()) })
    }

    /**
     * Returns live prayer facts for cross-device sync, querying Lychnikon directly
     * if [latest] is empty (e.g. before the first tick or while idle-paused).
     */
    fun currentOrQuery(context: Context): List<SignalValue> {
        val cached = latest.get()
        if (cached.isNotEmpty()) return cached
        val bundleBytes = runCatching { PolicyBundleFile.read(context) }.getOrDefault(ByteArray(0))
        if (!prayerInstalled(bundleBytes)) return emptyList()
        val now = ZonedDateTime.now()
        val civil = now.toLocalDate()
        val minute = now.hour * 60 + now.minute
        val dayStarts = dayStartsMinute(context)
        val served = readSnapshot(context) ?: return emptyList()
        val memory = refreshPrayer(load(context), served, civil, minute, dayStarts)
        store(context, memory)
        val facts = prayerFacts(memory, served, civil, minute, dayStarts)
        val at = now.toInstant().toEpochMilli()
        val signals = facts.map { signal(it, at) }
        latest.set(signals)
        return signals
    }

    fun start(context: Context) {
        val app = context.applicationContext
        appContext = app
        if (started.compareAndSet(false, true)) {
            // shortcut: a missing provider stays unwatched until the next process start
            val watching = prayerObserverRegistered {
                app.contentResolver.registerContentObserver(
                    uri,
                    true,
                    object : ContentObserver(Handler(Looper.getMainLooper())) {
                        override fun onChange(selfChange: Boolean) {
                            refresh(app)
                        }
                    },
                )
            }
            if (!watching) Log.i(TAG, "prayer provider is absent")
        }
        refresh(app)
    }

    fun refresh(context: Context) {
        val app = context.applicationContext
        appContext = app
        io.execute { refreshNow(app) }
    }

    private fun refreshNow(context: Context) {
        PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            PowerIds.EXT_LYCHNIKON,
        ) {
            val bundleBytes = try {
                PolicyBundleFile.read(context)
            } catch (error: Exception) {
                Log.w(TAG, "bundle was not read", error)
                ByteArray(0)
            }
            val installed = prayerInstalled(bundleBytes)
            val parsedBundle = PolicyBundleFile.parseCached(bundleBytes)
            val idlePaused = LocalPowerPrefsStore.pauseIdleWatchers() &&
                parsedBundle != null &&
                !extensionReferencedByEnabledRule(parsedBundle, PowerIds.EXT_LYCHNIKON)
            if (!installed || idlePaused) {
                latest.set(emptyList())
                cancelBoundary(context)
                if (!installed) Log.i(TAG, "prayer pack is not installed")
                ForegroundEnforcer.reconsider()
                refreshNetworkRulesAsync(context)
                AlarmRegistrar.sync(context)
                return
            }
            val now = ZonedDateTime.now()
            val civil = now.toLocalDate()
            val minute = now.hour * 60 + now.minute
            val dayStarts = dayStartsMinute(context)
            val served = readSnapshot(context)
            val memory = refreshPrayer(load(context), served, civil, minute, dayStarts)
            store(context, memory)
            val facts = if (served == null || served.liturgicalDate.isEmpty()) {
                rememberedPrayerFacts(memory, civil, minute, dayStarts)
            } else {
                prayerFacts(memory, served, civil, minute, dayStarts)
            }
            val at = now.toInstant().toEpochMilli()
            val signals = facts.map { signal(it, at) }
            val previous = prayerDoneFlags(latest.get())
            val next = prayerDoneFlags(signals)
            latest.set(signals)
            val hadSnapshot = hasSnapshot.getAndSet(true)
            if (shouldPostPrayerFacts(hadSnapshot, previous, next)) {
                onDoneFlagsChanged?.invoke()
            }
            Log.i(
                TAG,
                "queried completion as ${context.packageName} " +
                    "liturgical=${served?.liturgicalDate ?: "-"} " +
                    "morning=${served?.morning?.done ?: "-"} " +
                    "prevEvening=${served?.previousEveningDone ?: "-"} " +
                    "facts=${facts.size}",
            )
            scheduleBoundary(context, now, dayStarts)
            ForegroundEnforcer.reconsider()
            refreshNetworkRulesAsync(context)
            AlarmRegistrar.sync(context)
        }
    }

    private fun readSnapshot(context: Context): ServedSnapshot? {
        val cursor = try {
            context.contentResolver.query(uri, null, null, null, null)
        } catch (error: SecurityException) {
            Log.w(TAG, "completion query refused for ${context.packageName}", error)
            return null
        } catch (error: Exception) {
            Log.w(TAG, "completion query failed for ${context.packageName}", error)
            return null
        } ?: run {
            Log.i(TAG, "completion query returned nothing for ${context.packageName}")
            return null
        }
        cursor.use { rows ->
            if (!rows.moveToFirst()) return null
            fun text(column: String): String {
                val index = rows.getColumnIndex(column)
                if (index < 0) return ""
                return rows.getString(index) ?: ""
            }
            fun flag(column: String): Boolean {
                val index = rows.getColumnIndex(column)
                if (index < 0) return false
                return rows.getInt(index) != 0
            }
            fun nullableFlag(column: String): Boolean? {
                val index = rows.getColumnIndex(column)
                if (index < 0 || rows.isNull(index)) return null
                return rows.getInt(index) != 0
            }
            return ServedSnapshot(
                liturgicalDate = text("liturgical_date"),
                calendarDate = text("calendar_date"),
                morning = RoutineFact(flag("morning_done"), flag("morning_routine_enabled")),
                evening = RoutineFact(flag("evening_done"), flag("evening_routine_enabled")),
                weekday = RoutineFact(
                    flag("weekday_prayers_done"),
                    flag("weekday_prayers_routine_enabled"),
                ),
                plains = RoutineFact(
                    flag("evening_plains_done"),
                    flag("evening_plains_routine_enabled"),
                ),
                readingsDone = flag("readings_done"),
                previousEveningDone = nullableFlag("previous_evening_done"),
            )
        }
    }

    private fun signal(fact: PrayerFact, at: Long): SignalValue {
        val bool = fact.boolValue
        val value = if (bool != null) {
            Value.newBuilder().setBoolValue(bool).build()
        } else {
            Value.newBuilder().setIntValue(fact.intValue ?: -1).build()
        }
        return SignalValue.newBuilder()
            .setExtensionId(PRAYER_EXTENSION_ID)
            .setSignalId(fact.id)
            .setObservedAtUnixMs(at)
            .setExpiresAtUnixMs(
                nextPrayerSunrise(Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault()))
                    .toInstant()
                    .toEpochMilli(),
            )
            .setValue(value)
            .build()
    }

    private fun load(context: Context): PrayerMemory {
        val file = ledger(context)
        if (!file.exists()) return PrayerMemory()
        return runCatching { decodePrayer(file.readText()) }.getOrDefault(PrayerMemory())
    }

    private fun store(context: Context, memory: PrayerMemory) {
        runCatching { ledger(context).writeText(encodePrayer(memory)) }
    }

    private fun ledger(context: Context) = java.io.File(deviceFiles(context), FILE)

    private fun dayStartsMinute(context: Context): Int {
        val bytes = try {
            PolicyBundleFile.read(context)
        } catch (_: Exception) {
            return 0
        }
        if (bytes.isEmpty()) return 0
        val bundle = try {
            PolicyBundle.parseFrom(bytes)
        } catch (_: Exception) {
            return 0
        }
        return if (bundle.hasSettings()) bundle.settings.dayStartsMinute else 0
    }

    private fun scheduleBoundary(context: Context, now: ZonedDateTime, dayStartsMinute: Int) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val next = nextPrayerBoundary(now, dayStartsMinute)
        val pending = boundaryIntent(context)
        val at = next.toInstant().toEpochMilli()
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

    private fun boundaryIntent(context: Context) = android.app.PendingIntent.getBroadcast(
        context,
        0,
        Intent(context, PrayerBoundaryReceiver::class.java).setAction(PrayerBoundaryReceiver.BOUNDARY),
        android.app.PendingIntent.FLAG_UPDATE_CURRENT or android.app.PendingIntent.FLAG_IMMUTABLE,
    )
}

internal fun prayerObserverRegistered(register: () -> Unit): Boolean = try {
    register()
    true
} catch (_: SecurityException) {
    false
}

internal fun prayerInstalled(bytes: ByteArray): Boolean {
    if (bytes.isEmpty()) return false
    val bundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        return false
    }
    return bundle.extensionsList.any { row ->
        row.enabled && row.hasManifest() && row.manifest.id == PRAYER_EXTENSION_ID
    }
}
