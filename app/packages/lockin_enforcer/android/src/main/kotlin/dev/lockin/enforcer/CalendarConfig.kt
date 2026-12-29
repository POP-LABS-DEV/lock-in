package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.CalendarConfig
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.sync.v1.PolicyBundle
import java.time.Instant
import java.time.ZoneId

internal data class CalendarSettings(
    val actualsCalendarId: String = "",
    val planCalendarId: String = "",
    val dayStartMinute: Int = 0,
    val useFirstUnlock: Boolean = false,
    val graceMinutes: Int = 30,
    val minBlockMinutes: Int = 15,
    val mergeGapMinutes: Int = 5,
    val buckets: List<ActivityBucket> = emptyList(),
    val logScatteredPhone: Boolean = true,
    val scatteredLabel: String = "Scattered",
)

internal sealed class CalendarSettingsResult {
    data class Ready(val settings: CalendarSettings) : CalendarSettingsResult()
    data object Inactive : CalendarSettingsResult()
}

internal fun calendarSettings(bundle: PolicyBundle): CalendarSettingsResult {
    val installed = bundle.extensionsList.any { extension ->
        extension.enabled && extension.hasManifest() && extension.manifest.id == CALENDAR_EXTENSION_ID
    }
    if (!installed && !bundle.hasCalendar()) return CalendarSettingsResult.Inactive
    if (!bundle.hasCalendar()) return CalendarSettingsResult.Ready(CalendarSettings())
    return CalendarSettingsResult.Ready(bundle.calendar.toSettings().normalized())
}

internal fun calendarFlowIds(bundle: PolicyBundle): Set<String> {
    val ids = LinkedHashSet<String>()
    for (flow in bundle.flowsList) {
        val onFlow = flow.hasGate() && gateUsesCalendar(flow.gate)
        val onStep = flow.hasRespond() && flow.respond.stepsList.any { step ->
            step.hasGate() && gateUsesCalendar(step.gate)
        }
        if ((onFlow || onStep) && flow.id.isNotBlank()) ids += flow.id
    }
    return ids
}

internal fun calendarDayStartMs(
    nowMs: Long,
    zone: ZoneId,
    dayStartMinute: Int,
    useFirstUnlock: Boolean,
    firstUnlockMs: Long?,
): Long {
    val midnight = Instant.ofEpochMilli(nowMs)
        .atZone(zone)
        .toLocalDate()
        .atStartOfDay(zone)
        .toInstant()
        .toEpochMilli()
    if (useFirstUnlock) {
        if (firstUnlockMs != null && firstUnlockMs in midnight..nowMs) return firstUnlockMs
        return nowMs
    }
    val minute = dayStartMinute.coerceIn(0, 24 * 60 - 1)
    return midnight + minute * CALENDAR_MINUTE_MS
}

internal fun coalesceConfig(settings: CalendarSettings): CalendarCoalesceConfig =
    CalendarCoalesceConfig(
        minBlockMinutes = settings.minBlockMinutes,
        mergeGapMinutes = settings.mergeGapMinutes,
        logScatteredPhone = settings.logScatteredPhone,
        scatteredLabel = settings.scatteredLabel,
        buckets = settings.buckets,
    )

private fun CalendarSettings.normalized(): CalendarSettings = copy(
    graceMinutes = if (graceMinutes <= 0) 30 else graceMinutes,
    minBlockMinutes = if (minBlockMinutes <= 0) 15 else minBlockMinutes,
    mergeGapMinutes = if (mergeGapMinutes <= 0) 5 else mergeGapMinutes,
    scatteredLabel = scatteredLabel.ifBlank { "Scattered" },
)

private fun gateUsesCalendar(gate: Gate): Boolean {
    return when (gate.kindCase) {
        Gate.KindCase.ALL -> gate.all.gatesList.any(::gateUsesCalendar)
        Gate.KindCase.ANY -> gate.any.gatesList.any(::gateUsesCalendar)
        Gate.KindCase.NEGATE -> gateUsesCalendar(gate.negate)
        Gate.KindCase.SIGNAL -> gate.signal.extensionId == CALENDAR_EXTENSION_ID
        else -> false
    }
}

private fun CalendarConfig.toSettings(): CalendarSettings = CalendarSettings(
    actualsCalendarId = actualsCalendarId,
    planCalendarId = planCalendarId,
    dayStartMinute = dayStartMinute,
    useFirstUnlock = useFirstUnlock,
    graceMinutes = graceMinutes,
    minBlockMinutes = minBlockMinutes,
    mergeGapMinutes = mergeGapMinutes,
    buckets = bucketsList.mapNotNull { bucket ->
        if (bucket.id.isBlank()) return@mapNotNull null
        ActivityBucket(
            id = bucket.id,
            label = bucket.label,
            packageIds = bucket.packageIdsList.filter { it.isNotBlank() }.toSet(),
            placeIds = bucket.placeIdsList.filter { it.isNotBlank() }.toSet(),
            autoLog = bucket.autoLog,
        )
    },
    logScatteredPhone = logScatteredPhone,
    scatteredLabel = scatteredLabel,
)
