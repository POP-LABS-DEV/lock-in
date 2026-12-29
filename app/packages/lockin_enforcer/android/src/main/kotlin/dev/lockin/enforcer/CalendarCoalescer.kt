package dev.lockin.enforcer

internal const val CALENDAR_EXTENSION_ID = "lock-in.extension.calendar"
internal const val CALENDAR_AUTO_MARKER = "[lockin:auto]"
internal const val CALENDAR_SOURCE_PHONE = "source=phone"
internal const val CALENDAR_MINUTE_MS = 60_000L

internal data class ForegroundInterval(
    val packageName: String,
    val startMs: Long,
    val endMs: Long,
)

internal data class PlaceInterval(
    val placeId: String,
    val startMs: Long,
    val endMs: Long,
)

internal data class ActivityBucket(
    val id: String,
    val label: String,
    val packageIds: Set<String> = emptySet(),
    val placeIds: Set<String> = emptySet(),
    val autoLog: Boolean = true,
)

internal data class CalendarCoalesceConfig(
    val minBlockMinutes: Int = 15,
    val mergeGapMinutes: Int = 5,
    val logScatteredPhone: Boolean = true,
    val scatteredLabel: String = "Scattered",
    val buckets: List<ActivityBucket> = emptyList(),
)

internal data class CalendarBlock(
    val startMs: Long,
    val endMs: Long,
    val title: String,
    val description: String,
)

internal data class StoredCalendarEvent(
    val eventId: String,
    val startMs: Long,
    val endMs: Long,
    val title: String,
    val description: String,
    val allDay: Boolean = false,
)

/** Empty [CalendarWrite.eventId] inserts. Any other id updates that event. */
internal data class CalendarWrite(
    val eventId: String,
    val startMs: Long,
    val endMs: Long,
    val title: String,
    val description: String,
)

private data class Slice(
    val startMs: Long,
    val endMs: Long,
    val packageName: String,
    val placeId: String,
    val bucketId: String?,
)

/**
 * Turns foreground and place stretches into broad calendar blocks.
 * A gap shorter than [CalendarCoalesceConfig.mergeGapMinutes] stays inside the stretch.
 * One auto-logged bucket covering at least 65% of the active time names the block.
 * Otherwise a long phone stretch is [CalendarCoalesceConfig.scatteredLabel].
 */
internal fun coalesceCalendar(
    foreground: List<ForegroundInterval>,
    places: List<PlaceInterval>,
    config: CalendarCoalesceConfig,
): List<CalendarBlock> {
    val slices = slices(foreground, places, config.buckets)
    if (slices.isEmpty()) return emptyList()
    val mergeMs = config.mergeGapMinutes.coerceAtLeast(0) * CALENDAR_MINUTE_MS
    val minMs = config.minBlockMinutes.coerceAtLeast(0) * CALENDAR_MINUTE_MS
    val blocks = ArrayList<CalendarBlock>()
    var index = 0
    while (index < slices.size) {
        var end = index + 1
        while (end < slices.size && slices[end].startMs - slices[end - 1].endMs < mergeMs) {
            end++
        }
        blocks.addAll(blockFor(slices.subList(index, end), config, minMs))
        index = end
    }
    return blocks
}

internal fun calendarDescription(appMs: Map<String, Long>, placeMs: Map<String, Long>): String {
    val lines = ArrayList<String>()
    fun append(entries: Map<String, Long>, prefix: String) {
        val ordered = entries.entries.sortedWith(
            compareByDescending<Map.Entry<String, Long>> { it.value }.thenBy { it.key },
        )
        for ((name, ms) in ordered) {
            val minutes = (ms + CALENDAR_MINUTE_MS / 2) / CALENDAR_MINUTE_MS
            if (name.isNotBlank() && minutes > 0) lines += "$prefix$name ${minutes}m"
        }
    }
    append(appMs, "")
    append(placeMs, "place:")
    lines += CALENDAR_AUTO_MARKER
    lines += CALENDAR_SOURCE_PHONE
    return lines.joinToString("\n")
}

/** A manual note never keeps the auto marker, so a later sync will not overwrite it. */
internal fun manualCalendarNote(note: String): String =
    note.lineSequence()
        .map { it.trim() }
        .filter { it.isNotEmpty() && it != CALENDAR_AUTO_MARKER && it != CALENDAR_SOURCE_PHONE }
        .joinToString("\n")

/**
 * Matches each desired auto block to an existing `[lockin:auto]` event when they overlap.
 * A user event that no longer has the marker and covers at least half the block is left alone.
 */
internal fun reconcileAutoBlocks(
    desired: List<CalendarBlock>,
    stored: List<StoredCalendarEvent>,
): List<CalendarWrite> {
    val used = HashSet<String>()
    val writes = ArrayList<CalendarWrite>()
    for (block in desired.sortedBy { it.startMs }) {
        val duration = block.endMs - block.startMs
        if (duration <= 0L) continue
        val ownedByUser = stored.any { event ->
            !event.allDay &&
                !event.description.contains(CALENDAR_AUTO_MARKER) &&
                overlap(block.startMs, block.endMs, event.startMs, event.endMs) * 2 >= duration
        }
        if (ownedByUser) continue
        val match = stored
            .asSequence()
            .filter { event ->
                event.eventId !in used &&
                    !event.allDay &&
                    event.description.contains(CALENDAR_AUTO_MARKER) &&
                    overlap(block.startMs, block.endMs, event.startMs, event.endMs) > 0L
            }
            .maxByOrNull { overlap(block.startMs, block.endMs, it.startMs, it.endMs) }
        if (match == null) {
            writes += CalendarWrite("", block.startMs, block.endMs, block.title, block.description)
            continue
        }
        used += match.eventId
        if (match.startMs == block.startMs &&
            match.endMs == block.endMs &&
            match.title == block.title &&
            match.description == block.description
        ) {
            continue
        }
        writes += CalendarWrite(match.eventId, block.startMs, block.endMs, block.title, block.description)
    }
    return writes
}

private fun blockFor(
    session: List<Slice>,
    config: CalendarCoalesceConfig,
    minMs: Long,
): List<CalendarBlock> {
    if (session.isEmpty()) return emptyList()
    val start = session.first().startMs
    val end = session.last().endMs
    val activeMs = session.sumOf { (it.endMs - it.startMs).coerceAtLeast(0L) }
    if (end - start < minMs && activeMs < minMs) return emptyList()
    val byBucket = LinkedHashMap<String, Long>()
    val appMs = LinkedHashMap<String, Long>()
    val placeMs = LinkedHashMap<String, Long>()
    var screenMs = 0L
    for (slice in session) {
        val span = (slice.endMs - slice.startMs).coerceAtLeast(0L)
        if (slice.packageName.isNotEmpty()) {
            screenMs += span
            appMs[slice.packageName] = (appMs[slice.packageName] ?: 0L) + span
        }
        if (slice.placeId.isNotEmpty()) {
            placeMs[slice.placeId] = (placeMs[slice.placeId] ?: 0L) + span
        }
        val bucketId = slice.bucketId ?: continue
        byBucket[bucketId] = (byBucket[bucketId] ?: 0L) + span
    }
    val winner = byBucket.maxByOrNull { it.value }
    val winnerBucket = winner?.let { won -> config.buckets.firstOrNull { it.id == won.key } }
    val title = if (
        winner != null &&
        winnerBucket != null &&
        winnerBucket.autoLog &&
        activeMs > 0L &&
        winner.value * 100 >= activeMs * 65
    ) {
        winnerBucket.label.ifBlank { winnerBucket.id }
    } else if (config.logScatteredPhone && screenMs >= minMs) {
        config.scatteredLabel.ifBlank { "Scattered" }
    } else {
        return emptyList()
    }
    return listOf(
        CalendarBlock(
            startMs = start,
            endMs = end,
            title = title,
            description = calendarDescription(appMs, placeMs),
        ),
    )
}

private fun slices(
    foreground: List<ForegroundInterval>,
    places: List<PlaceInterval>,
    buckets: List<ActivityBucket>,
): List<Slice> {
    val apps = foreground.filter { it.packageName.isNotBlank() && it.endMs > it.startMs }
    val located = places.filter { it.placeId.isNotBlank() && it.endMs > it.startMs }
    val points = sortedSetOf<Long>()
    for (interval in apps) {
        points += interval.startMs
        points += interval.endMs
    }
    for (interval in located) {
        points += interval.startMs
        points += interval.endMs
    }
    val cuts = points.toList()
    if (cuts.size < 2) return emptyList()
    val out = ArrayList<Slice>()
    for (index in 0 until cuts.lastIndex) {
        val start = cuts[index]
        val end = cuts[index + 1]
        if (end <= start) continue
        val app = apps
            .filter { it.startMs <= start && it.endMs > start }
            .maxByOrNull { it.startMs }
        val activePlaces = located.filter { it.startMs <= start && it.endMs > start }
        val place = activePlaces.firstOrNull { candidate ->
            buckets.any { candidate.placeId in it.placeIds }
        } ?: activePlaces.firstOrNull()
        if (app == null && place == null) continue
        val packageName = app?.packageName.orEmpty()
        val placeId = place?.placeId.orEmpty()
        val bucket = bucketFor(packageName, placeId, buckets)
        val slice = Slice(start, end, packageName, placeId, bucket?.id)
        val previous = out.lastOrNull()
        if (previous != null &&
            previous.endMs == slice.startMs &&
            previous.packageName == slice.packageName &&
            previous.placeId == slice.placeId &&
            previous.bucketId == slice.bucketId
        ) {
            out[out.lastIndex] = previous.copy(endMs = slice.endMs)
        } else {
            out += slice
        }
    }
    return out
}

private fun bucketFor(
    packageName: String,
    placeId: String,
    buckets: List<ActivityBucket>,
): ActivityBucket? {
    if (placeId.isNotEmpty()) {
        val placeBucket = buckets.firstOrNull { placeId in it.placeIds }
        if (placeBucket != null) return placeBucket
    }
    if (packageName.isNotEmpty()) {
        return buckets.firstOrNull { packageName in it.packageIds }
    }
    return null
}

private fun overlap(start: Long, end: Long, otherStart: Long, otherEnd: Long): Long {
    val from = maxOf(start, otherStart)
    val to = minOf(end, otherEnd)
    return (to - from).coerceAtLeast(0L)
}
