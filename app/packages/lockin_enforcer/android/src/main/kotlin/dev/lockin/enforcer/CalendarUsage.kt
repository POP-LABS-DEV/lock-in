package dev.lockin.enforcer

import android.content.Context
import java.io.File
import java.time.Instant
import java.time.ZoneId

private const val PREFS = "lockin_calendar"
private const val KEY_DAY = "first_unlock_day"
private const val KEY_MS = "first_unlock_ms"

internal fun calendarForegroundIntervals(
    context: Context,
    dayStartMs: Long,
    nowMs: Long,
    livePackage: String,
    liveSinceMs: Long,
): List<ForegroundInterval> {
    if (dayStartMs >= nowMs) return emptyList()
    val live = livePackage.takeIf { it.isNotEmpty() }?.let { packageName ->
        if (liveSinceMs in 1..nowMs) LiveForeground(packageName, liveSinceMs) else null
    }
    val folded = UsageSessions.fold(
        events = UsageSessions.collect(UsageStatsSource(context), dayStartMs, nowMs + 1),
        selfPackage = context.packageName,
        nowUnixMs = nowMs,
        live = live,
        carried = null,
        floorUnixMs = dayStartMs,
        extraHidden = UsageStatsSource.homeLauncherPackages(context),
        screenInteractive = UsageStatsSource.isScreenInteractive(context),
    )
    return folded.spans.mapNotNull { span ->
        if (span.foregroundMs <= 0L || span.packageName == context.packageName) return@mapNotNull null
        ForegroundInterval(span.packageName, span.startUnixMs, span.startUnixMs + span.foregroundMs)
    }
}

internal fun calendarPlaceIntervals(
    context: Context,
    dayStartMs: Long,
    nowMs: Long,
): List<PlaceInterval> {
    // Trailing dwell totals, not a place history. The interval ends at the last tick.
    val file = File(deviceFiles(context), "place-dwell.txt")
    if (!file.isFile) return emptyList()
    val dwell = try {
        PlaceDwellState.decode(file.readText())
    } catch (_: Exception) {
        return emptyList()
    }
    if (dwell.lastTickUnixMs < dayStartMs) return emptyList()
    val end = minOf(dwell.lastTickUnixMs, nowMs)
    return dwell.dwellMsByPlace.mapNotNull { (id, ms) ->
        if (id.isBlank() || ms <= 0L) return@mapNotNull null
        val start = maxOf(dayStartMs, end - ms)
        if (end <= start) null else PlaceInterval(id, start, end)
    }
}

internal fun noteCalendarUnlock(context: Context, nowMs: Long) {
    val day = Instant.ofEpochMilli(nowMs).atZone(ZoneId.systemDefault()).toLocalDate().toString()
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    if (prefs.getString(KEY_DAY, "") == day) return
    prefs.edit().putString(KEY_DAY, day).putLong(KEY_MS, nowMs).apply()
}

internal fun rememberedCalendarUnlock(context: Context, nowMs: Long, zone: ZoneId): Long? {
    val day = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate().toString()
    val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    if (prefs.getString(KEY_DAY, "") != day) return null
    return prefs.getLong(KEY_MS, 0L).takeIf { it > 0L }
}
