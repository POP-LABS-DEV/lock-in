package dev.lockin.enforcer

internal const val WEARABLE_EXTENSION_ID = "lock-in.extension.wearable"

internal const val WEARABLE_WINDOW_15_MS = 15L * 60L * 1000L

internal const val WEARABLE_WINDOW_60_MS = 60L * 60L * 1000L

internal data class HrPoint(val unixMs: Long, val bpm: Int)

internal data class WearableFact(
    val id: String,
    val intValue: Long = 0,
    val boolValue: Boolean? = null,
)

/**
 * Facts for samples whose timestamps fall inside the last 60 minutes.
 * An empty window publishes nothing so a fail-closed rule can block.
 * [hr_max_15m] is 0 when the hour still has samples but the last 15 minutes do not.
 */
internal fun wearableFacts(
    points: List<HrPoint>,
    nowMs: Long,
    linked: Boolean,
): List<WearableFact> {
    val fresh = points.filter { point ->
        point.bpm in 1..250 &&
            point.unixMs <= nowMs &&
            nowMs - point.unixMs <= WEARABLE_WINDOW_60_MS
    }
    if (fresh.isEmpty()) return emptyList()
    val newest = fresh.maxBy { it.unixMs }
    val within15 = fresh.filter { nowMs - it.unixMs <= WEARABLE_WINDOW_15_MS }
    val max15 = if (within15.isEmpty()) 0 else within15.maxOf { it.bpm }
    val ageS = ((nowMs - newest.unixMs) / 1000L).coerceAtLeast(0L)
    return listOf(
        WearableFact("hr_bpm", newest.bpm.toLong()),
        WearableFact("hr_max_15m", max15.toLong()),
        WearableFact("hr_max_60m", fresh.maxOf { it.bpm }.toLong()),
        WearableFact("sample_age_s", ageS),
        WearableFact("watch_linked", boolValue = linked),
    )
}
