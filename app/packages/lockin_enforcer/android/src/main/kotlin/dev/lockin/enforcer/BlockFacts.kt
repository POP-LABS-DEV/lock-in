package dev.lockin.enforcer

import dev.lockin.proto.activity.v1.ActivityLog

/** Lines the cover adds when the matching switch is on. No scores. */
internal object BlockFacts {
    private const val MINUTE_MS = 60_000L
    private const val DAY_MINUTES = 1_440L

    fun localDay(atUnixMs: Long, offsetMinutes: Int, dayStartsMinute: Int): Long {
        val shift = offsetMinutes.toLong() - dayStartsMinute.toLong()
        return Math.floorDiv(Math.floorDiv(atUnixMs, MINUTE_MS) + shift, DAY_MINUTES)
    }

    fun statsLine(
        log: ActivityLog,
        flowId: String,
        appId: String,
        nowMs: Long,
        offsetMinutes: Int,
        dayStartsMinute: Int,
    ): String {
        val day = localDay(nowMs, offsetMinutes, dayStartsMinute)
        val blocks = log.blocksList.count { record ->
            (flowId.isEmpty() || record.flowId == flowId) &&
                localDay(record.atUnixMs, offsetMinutes, dayStartsMinute) == day
        }
        var foregroundMs = if (appId.isEmpty()) {
            0L
        } else {
            log.samplesList
                .filter { sample ->
                    sample.appId == appId &&
                        localDay(sample.startUnixMs, offsetMinutes, dayStartsMinute) == day
                }
                .sumOf { it.foregroundMs }
        }
        if (appId.isNotEmpty() && log.openPackage == appId && log.openSinceUnixMs > 0L) {
            val openDay = localDay(log.openSinceUnixMs, offsetMinutes, dayStartsMinute)
            if (openDay == day) foregroundMs += (nowMs - log.openSinceUnixMs).coerceAtLeast(0L)
        }
        return formatStats(blocks, foregroundMs)
    }

    fun formatStats(blocks: Int, foregroundMs: Long): String {
        val count = if (blocks == 1) "1 block today" else "$blocks blocks today"
        if (foregroundMs <= 0L) return count
        val minutes = foregroundMs / MINUTE_MS
        val time = if (minutes < 1) "under a minute in this app" else "$minutes min in this app"
        return "$count · $time"
    }

    fun sourceLine(
        titles: Map<String, String>,
        flowId: String,
        also: List<String>,
        origin: String,
        appId: String,
    ): String {
        val name = titles[flowId]?.takeIf { it.isNotBlank() } ?: flowId.ifBlank { "No rule" }
        val from = listOf(origin, appId).filter { it.isNotBlank() }.joinToString(" · ")
        val extra = also.map { id -> titles[id]?.takeIf { it.isNotBlank() } ?: id }
            .filter { it.isNotBlank() }
        val lines = mutableListOf(name)
        if (from.isNotBlank()) lines += from
        if (extra.isNotEmpty()) lines += "Also ${extra.joinToString(", ")}"
        return lines.joinToString("\n")
    }
}
