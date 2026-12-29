package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.CalendarContract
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
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

internal data class CalendarDayView(
    val entries: List<CalendarEntryView> = emptyList(),
    val gaps: List<CalendarGap> = emptyList(),
    val suggestions: List<CalendarSuggestionView> = emptyList(),
)

/**
 * Writes smoothed phone blocks into the Actuals calendar and publishes gap facts.
 * The plan calendar is read only. A desktop writer can use `source=desktop` beside
 * the `source=phone` marker this watch writes.
 */
internal object CalendarWatch {
    private const val TAG = "Calendar"
    private const val REFRESH_MS = 15 * 60 * 1000L
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private val flowIds = AtomicReference<Set<String>>(emptySet())
    private val inFlight = AtomicBoolean(false)
    private val pending = AtomicBoolean(false)
    private val lastAttempt = AtomicLong(0L)
    private val ignoreObserverUntil = AtomicLong(0L)
    private val livePackage = AtomicReference("")
    private val liveSince = AtomicLong(0L)
    private var observer: ContentObserver? = null

    fun current(): List<SignalValue> = latest.get()

    fun blocks(flowId: String, contributing: List<String>, explanation: String): Boolean {
        if (explanation.contains(CALENDAR_EXTENSION_ID)) return true
        val ids = flowIds.get()
        if (flowId.isNotEmpty() && flowId in ids) return true
        return contributing.any { it.isNotEmpty() && it in ids }
    }

    fun noteBundle(bytes: ByteArray) {
        val bundle = try {
            if (bytes.isEmpty()) PolicyBundle.getDefaultInstance() else PolicyBundle.parseFrom(bytes)
        } catch (_: Exception) {
            return
        }
        flowIds.set(calendarFlowIds(bundle))
    }

    fun refresh(context: Context) {
        val app = context.applicationContext
        scope.launch { refreshNow(app) }
    }

    fun onUnlock(context: Context) {
        noteCalendarUnlock(context.applicationContext, System.currentTimeMillis())
        onVisible(context, "")
    }

    fun onVisible(context: Context, packageName: String) {
        val app = context.applicationContext
        if (packageName.isNotEmpty() && packageName != app.packageName) {
            if (packageName != livePackage.get()) {
                livePackage.set(packageName)
                liveSince.set(System.currentTimeMillis())
            }
        } else if (packageName == app.packageName) {
            livePackage.set("")
            liveSince.set(0L)
        }
        if (System.currentTimeMillis() - lastAttempt.get() < REFRESH_MS) return
        refresh(app)
    }

    fun requestAccess(context: Context) {
        if (CalendarStore.granted(context)) {
            refresh(context)
            return
        }
        context.startActivity(
            Intent(context, CalendarPermissionActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }

    fun listCalendars(context: Context): List<DeviceCalendar> = CalendarStore.list(context)

    fun daySummary(context: Context, nowMs: Long): CalendarDayView {
        val ready = readySettings(context) ?: return CalendarDayView()
        if (!CalendarStore.granted(context)) return CalendarDayView()
        val zone = ZoneId.systemDefault()
        val start = dayStart(context, nowMs, zone, ready)
        val dayEnd = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate().plusDays(1)
            .atStartOfDay(zone).toInstant().toEpochMilli()
        return summary(context, ready, start, dayEnd, nowMs)
    }

    fun writeManual(
        context: Context,
        startMs: Long,
        endMs: Long,
        title: String,
        note: String,
        eventId: String,
    ) {
        val ready = readySettings(context) ?: error("Choose a calendar first.")
        val calendarId = ready.actualsCalendarId.toLongOrNull() ?: error("Choose a calendar first.")
        if (!CalendarStore.granted(context)) error("Calendar permission is missing.")
        if (endMs <= startMs) error("The end has to be after the start.")
        ignoreObserverUntil.set(System.currentTimeMillis() + 2_000L)
        val clean = manualCalendarNote(note)
        val existing = eventId.toLongOrNull()
        if (existing == null) {
            CalendarStore.insert(context, calendarId, startMs, endMs, title, clean)
        } else {
            CalendarStore.update(context, calendarId, existing, startMs, endMs, title, clean)
        }
        refresh(context)
    }

    private suspend fun refreshNow(context: Context) {
        if (!inFlight.compareAndSet(false, true)) {
            pending.set(true)
            return
        }
        try {
            do {
                pending.set(false)
                refreshOnce(context)
            } while (pending.get())
        } finally {
            inFlight.set(false)
        }
    }

    private fun refreshOnce(context: Context) {
        PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            PowerIds.EXT_CALENDAR,
        ) {
            lastAttempt.set(System.currentTimeMillis())
            val bundle = readBundle(context)
            flowIds.set(calendarFlowIds(bundle))
            when (val loaded = calendarSettings(bundle)) {
                CalendarSettingsResult.Inactive -> {
                    latest.set(emptyList())
                    cancelBoundary(context)
                    ForegroundEnforcer.reconsider()
                    return
                }
                is CalendarSettingsResult.Ready -> {
                    val hasActuals = loaded.settings.actualsCalendarId.isNotBlank()
                    val idlePaused = LocalPowerPrefsStore.pauseIdleWatchers() &&
                        !hasActuals &&
                        !extensionReferencedByEnabledRule(bundle, PowerIds.EXT_CALENDAR)
                    if (idlePaused) {
                        cancelBoundary(context)
                        return
                    }
                    sync(context, loaded.settings)
                }
            }
        }
    }

    private fun sync(context: Context, settings: CalendarSettings) {
        scheduleBoundary(context)
        watchContent(context)
        if (!CalendarStore.granted(context)) {
            latest.set(emptyList())
            ForegroundEnforcer.reconsider()
            return
        }
        val calendarId = settings.actualsCalendarId.toLongOrNull()
        if (calendarId == null) {
            latest.set(emptyList())
            ForegroundEnforcer.reconsider()
            return
        }
        try {
            val now = System.currentTimeMillis()
            val zone = ZoneId.systemDefault()
            val start = dayStart(context, now, zone, settings)
            val dayEnd = Instant.ofEpochMilli(now).atZone(zone).toLocalDate().plusDays(1)
                .atStartOfDay(zone).toInstant().toEpochMilli()
            val existing = CalendarStore.events(context, calendarId, start, maxOf(dayEnd, now))
            val blocks = coalesceCalendar(
                calendarForegroundIntervals(context, start, now, livePackage.get(), liveSince.get()),
                calendarPlaceIntervals(context, start, now),
                coalesceConfig(settings),
            )
            apply(context, calendarId, blocks, existing)
            val fresh = CalendarStore.events(context, calendarId, start, maxOf(dayEnd, now))
            publish(fresh, start, now, settings.graceMinutes)
        } catch (error: SecurityException) {
            Log.w(TAG, "calendar permission was denied", error)
            latest.set(emptyList())
        } catch (error: Exception) {
            Log.w(TAG, "calendar read failed", error)
        }
        ForegroundEnforcer.reconsider()
    }

    private fun apply(
        context: Context,
        calendarId: Long,
        blocks: List<CalendarBlock>,
        existing: List<StoredCalendarEvent>,
    ) {
        val writes = reconcileAutoBlocks(blocks, existing)
        if (writes.isEmpty()) return
        ignoreObserverUntil.set(System.currentTimeMillis() + 2_000L)
        for (write in writes) {
            val eventId = write.eventId.toLongOrNull()
            if (eventId == null) {
                CalendarStore.insert(
                    context, calendarId, write.startMs, write.endMs, write.title, write.description,
                )
            } else {
                CalendarStore.update(
                    context, calendarId, eventId, write.startMs, write.endMs, write.title, write.description,
                )
            }
        }
    }

    private fun publish(events: List<StoredCalendarEvent>, dayStartMs: Long, nowMs: Long, graceMinutes: Int) {
        val facts = calendarFacts(events.map { it.toInterval() }, dayStartMs, nowMs, graceMinutes)
        val at = System.currentTimeMillis()
        latest.set(
            listOf(
                signal("unlogged_minutes_today", facts.unloggedMinutesToday, at),
                signal("largest_gap_minutes", facts.largestGapMinutes, at),
                signal("minutes_since_last_entry", facts.minutesSinceLastEntry, at),
                signal("unlogged_gap_count", facts.unloggedGapCount, at),
            ),
        )
    }

    private fun summary(
        context: Context,
        settings: CalendarSettings,
        dayStartMs: Long,
        dayEndMs: Long,
        nowMs: Long,
    ): CalendarDayView {
        val actualsId = settings.actualsCalendarId.toLongOrNull() ?: return CalendarDayView()
        val events = CalendarStore.events(context, actualsId, dayStartMs, maxOf(dayEndMs, nowMs))
        val facts = calendarFacts(events.map { it.toInterval() }, dayStartMs, nowMs, settings.graceMinutes)
        val planId = settings.planCalendarId.toLongOrNull()
        val plans = if (planId == null) emptyList() else {
            CalendarStore.events(context, planId, dayStartMs, maxOf(dayEndMs, nowMs))
        }
        return CalendarDayView(
            entries = events.map { event ->
                CalendarEntryView(
                    eventId = event.eventId,
                    title = event.title,
                    note = event.description,
                    startMs = event.startMs,
                    endMs = event.endMs,
                    autoLogged = event.description.contains(CALENDAR_AUTO_MARKER),
                )
            },
            gaps = facts.gaps,
            suggestions = suggestions(plans, facts.gaps),
        )
    }

    private fun readySettings(context: Context): CalendarSettings? {
        val loaded = calendarSettings(readBundle(context))
        val ready = loaded as? CalendarSettingsResult.Ready ?: return null
        if (ready.settings.actualsCalendarId.isBlank()) return null
        return ready.settings
    }

    private fun dayStart(context: Context, nowMs: Long, zone: ZoneId, settings: CalendarSettings): Long =
        calendarDayStartMs(
            nowMs,
            zone,
            settings.dayStartMinute,
            settings.useFirstUnlock,
            rememberedCalendarUnlock(context, nowMs, zone),
        )

    private fun watchContent(context: Context) {
        if (observer != null) return
        val app = context.applicationContext
        val created = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                if (System.currentTimeMillis() < ignoreObserverUntil.get()) return
                refresh(app)
            }
        }
        observer = created
        app.contentResolver.registerContentObserver(CalendarContract.Events.CONTENT_URI, true, created)
    }

    private fun scheduleBoundary(context: Context) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val at = System.currentTimeMillis() + REFRESH_MS
        val pendingIntent = boundaryIntent(context)
        try {
            if (manager.canScheduleExactAlarms()) {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pendingIntent)
                return
            }
        } catch (_: SecurityException) {
            // Fall through to the inexact alarm.
        }
        manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pendingIntent)
    }

    private fun cancelBoundary(context: Context) {
        context.getSystemService(AlarmManager::class.java)?.cancel(boundaryIntent(context))
    }

    private fun boundaryIntent(context: Context): PendingIntent =
        PendingIntent.getBroadcast(
            context,
            2,
            Intent(context, CalendarBoundaryReceiver::class.java)
                .setAction(CalendarBoundaryReceiver.BOUNDARY),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private fun readBundle(context: Context): PolicyBundle {
        val bytes = try {
            PolicyBundleFile.read(context)
        } catch (_: Exception) {
            return PolicyBundle.getDefaultInstance()
        }
        return try {
            if (bytes.isEmpty()) PolicyBundle.getDefaultInstance() else PolicyBundle.parseFrom(bytes)
        } catch (_: Exception) {
            PolicyBundle.getDefaultInstance()
        }
    }
}

internal fun openCalendarQuickLog(context: Context) {
    val launch = context.packageManager.getLaunchIntentForPackage(context.packageName) ?: return
    launch.putExtra("lockin_calendar_gap", 1)
    launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    try {
        context.startActivity(launch)
    } catch (error: Exception) {
        Log.w("Calendar", "calendar quick log did not open", error)
    }
}

private fun suggestions(
    plans: List<StoredCalendarEvent>,
    gaps: List<CalendarGap>,
): List<CalendarSuggestionView> {
    if (gaps.isEmpty()) return emptyList()
    return plans.mapNotNull { event ->
        if (event.allDay || event.title.isBlank()) return@mapNotNull null
        val hits = gaps.any { gap ->
            val from = maxOf(gap.startMs, event.startMs)
            val to = minOf(gap.endMs, event.endMs)
            to > from
        }
        if (!hits) return@mapNotNull null
        CalendarSuggestionView(event.title, event.startMs, event.endMs)
    }
}

private fun StoredCalendarEvent.toInterval(): ActualInterval =
    ActualInterval(startMs, endMs, allDay)

private fun signal(id: String, value: Long, at: Long): SignalValue =
    SignalValue.newBuilder()
        .setExtensionId(CALENDAR_EXTENSION_ID)
        .setSignalId(id)
        .setObservedAtUnixMs(at)
        .setValue(Value.newBuilder().setIntValue(value).build())
        .build()
