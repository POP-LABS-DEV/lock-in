package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.SignalValue
import java.time.LocalDate
import java.time.ZonedDateTime
import java.time.temporal.ChronoUnit

internal const val PRAYER_EXTENSION_ID = "lock-in.extension.chrisalexanderpop.lychnikon"

/**
 * A later reading of Lychnikon should post shared facts only after the first
 * snapshot, and only when a done flag actually changed.
 */
internal fun shouldPostPrayerFacts(
    hadSnapshot: Boolean,
    previous: Map<String, Boolean>,
    next: Map<String, Boolean>,
): Boolean = hadSnapshot && next.isNotEmpty() && previous != next

internal fun prayerDoneFlags(signals: List<SignalValue>): Map<String, Boolean> {
    val flags = linkedMapOf<String, Boolean>()
    for (signal in signals) {
        if (!signal.signalId.endsWith("_done")) continue
        val value = signal.value ?: continue
        if (!value.hasBoolValue()) continue
        flags[signal.signalId] = value.boolValue
    }
    return flags
}

internal const val PRAYER_SUNRISE_MINUTE = 6 * 60

internal data class RoutineFact(val done: Boolean, val enabled: Boolean)

/** One row from the completion provider, before Lock-In remembers it. */
internal data class ServedSnapshot(
    val liturgicalDate: String,
    val calendarDate: String,
    val morning: RoutineFact,
    val evening: RoutineFact,
    val weekday: RoutineFact,
    val plains: RoutineFact,
    val readingsDone: Boolean,
    val previousEveningDone: Boolean? = null,
)

/** What Lock-In still knows after the provider stops serving a closed day. */
internal data class PrayerMemory(
    val seen: SeenPrayer? = null,
    val closedPrayer: String = "",
    val closedReadings: String = "",
    val missOn: Map<String, String> = emptyMap(),
)

internal data class SeenPrayer(
    val liturgicalDate: String,
    val calendarDate: String,
    val morning: RoutineFact,
    val evening: RoutineFact,
    val weekday: RoutineFact,
    val plains: RoutineFact,
    val readingsDate: String,
    val readingsDone: Boolean,
    val previousEveningDone: Boolean? = null,
)

/** A fact the rule can compare. One of the two values is set. */
internal data class PrayerFact(
    val id: String,
    val boolValue: Boolean? = null,
    val intValue: Long? = null,
)

internal fun prayerDate(civil: LocalDate, minuteOfDay: Int): LocalDate =
    if (minuteOfDay < PRAYER_SUNRISE_MINUTE) civil.minusDays(1) else civil

/** Usage-day date. [dayStartsMinute] 0 keeps civil midnight. */
internal fun readingsDate(civil: LocalDate, minuteOfDay: Int, dayStartsMinute: Int): LocalDate =
    if (dayStartsMinute > 0 && minuteOfDay < dayStartsMinute) civil.minusDays(1) else civil

/**
 * Closes any stored day the clock has passed, then keeps the new snapshot.
 * A disabled routine does not record a miss. A later completion does not clear one.
 * Readings follow [dayStartsMinute], not civil midnight. A snapshot whose calendar
 * date is already the next civil day is ignored until that reset.
 */
internal fun refreshPrayer(
    memory: PrayerMemory,
    served: ServedSnapshot?,
    civil: LocalDate,
    minuteOfDay: Int,
    dayStartsMinute: Int = 0,
): PrayerMemory {
    val closed = closePrayer(memory, civil, minuteOfDay, dayStartsMinute)
    if (served == null || served.liturgicalDate.isEmpty()) return closed
    val previous = closed.seen
    val readingsDay = readingsDate(civil, minuteOfDay, dayStartsMinute).toString()
    val carryPreviousDay = dayStartsMinute > 0 && minuteOfDay < dayStartsMinute
    val readingsToday = served.calendarDate == readingsDay
    val preserved =
        previous != null && previous.readingsDate == readingsDay && previous.readingsDone
    val nextReadingsDone = when {
        !readingsToday -> previous?.readingsDone == true
        carryPreviousDay -> served.readingsDone || preserved
        else -> served.readingsDone
    }
    val previousEveningDone = when {
        served.previousEveningDone != null -> served.previousEveningDone
        previous != null && previous.liturgicalDate == prevDate(served.liturgicalDate) ->
            previous.evening.done
        previous != null && previous.liturgicalDate == served.liturgicalDate ->
            previous.previousEveningDone
        else -> null
    }
    return closed.copy(
        seen = SeenPrayer(
            liturgicalDate = served.liturgicalDate,
            calendarDate = served.calendarDate,
            morning = served.morning,
            evening = served.evening,
            weekday = served.weekday,
            plains = served.plains,
            readingsDate = if (readingsToday) served.calendarDate else previous?.readingsDate.orEmpty(),
            readingsDone = nextReadingsDone,
            previousEveningDone = previousEveningDone,
        ),
    )
}

internal fun closePrayer(
    memory: PrayerMemory,
    civil: LocalDate,
    minuteOfDay: Int,
    dayStartsMinute: Int = 0,
): PrayerMemory {
    val seen = memory.seen ?: return memory
    val prayer = prayerDate(civil, minuteOfDay).toString()
    var miss = memory.missOn
    var closedPrayer = memory.closedPrayer
    var closedReadings = memory.closedReadings
    if (seen.liturgicalDate.isNotEmpty() &&
        seen.liturgicalDate < prayer &&
        seen.liturgicalDate > closedPrayer
    ) {
        miss = miss + prayerMisses(seen)
        closedPrayer = seen.liturgicalDate
    }
    val today = readingsDate(civil, minuteOfDay, dayStartsMinute).toString()
    if (seen.readingsDate.isNotEmpty() &&
        seen.readingsDate < today &&
        seen.readingsDate > closedReadings
    ) {
        if (!seen.readingsDone) miss = miss + ("readings" to nextDate(seen.readingsDate))
        closedReadings = seen.readingsDate
    }
    return memory.copy(
        closedPrayer = closedPrayer,
        closedReadings = closedReadings,
        missOn = miss,
    )
}

/**
 * Facts still known when the completion provider is down.
 * A snapshot from today's prayer day keeps `morning_done` and the other
 * flags. A previous day does not, so a new morning is not marked done.
 */
internal fun rememberedPrayerFacts(
    memory: PrayerMemory,
    civil: LocalDate,
    minuteOfDay: Int,
    dayStartsMinute: Int = 0,
): List<PrayerFact> {
    val closed = closePrayer(memory, civil, minuteOfDay, dayStartsMinute)
    val seen = closed.seen ?: return prayerFacts(closed, null, civil, minuteOfDay, dayStartsMinute)
    val prayer = prayerDate(civil, minuteOfDay).toString()
    val calendar = civil.toString()
    if (seen.liturgicalDate != prayer && seen.calendarDate != calendar) {
        return prayerFacts(closed, null, civil, minuteOfDay, dayStartsMinute)
    }
    return prayerFacts(
        closed,
        ServedSnapshot(
            liturgicalDate = seen.liturgicalDate,
            calendarDate = seen.calendarDate,
            morning = seen.morning,
            evening = seen.evening,
            weekday = seen.weekday,
            plains = seen.plains,
            readingsDone = seen.readingsDone,
            previousEveningDone = seen.previousEveningDone,
        ),
        civil,
        minuteOfDay,
        dayStartsMinute,
    )
}

internal fun prayerFacts(
    memory: PrayerMemory,
    served: ServedSnapshot?,
    civil: LocalDate,
    minuteOfDay: Int,
    dayStartsMinute: Int = 0,
): List<PrayerFact> {
    val prayer = prayerDate(civil, minuteOfDay)
    val readingsDay = readingsDate(civil, minuteOfDay, dayStartsMinute)
    val days = listOf(
        "morning" to prayer,
        "evening" to prayer,
        "weekday_prayers" to prayer,
        "evening_plains" to prayer,
        "readings" to readingsDay,
    ).map { (id, day) ->
        PrayerFact(id = "${id}_days_since_miss", intValue = daysSince(memory.missOn[id], day))
    }
    val previousEvening = resolvePreviousEveningDone(memory, served, prayer)
    val previousEveningFacts = if (previousEvening != null) {
        listOf(PrayerFact("previous_evening_done", boolValue = previousEvening))
    } else {
        emptyList()
    }
    if (served == null || served.liturgicalDate.isEmpty()) return previousEveningFacts + days
    val seen = memory.seen
    val carryPreviousDay = dayStartsMinute > 0 && minuteOfDay < dayStartsMinute
    val preserved = seen != null && seen.readingsDone && seen.readingsDate == readingsDay.toString()
    val readingsDone = when {
        served.calendarDate != readingsDay.toString() -> preserved
        carryPreviousDay -> served.readingsDone || preserved
        else -> served.readingsDone
    }
    return liveFacts(served, readingsDone) + previousEveningFacts + days
}

/** Next 6:00 AM strictly after [now]. A fact published at 6:00 lasts until the following morning. */
internal fun nextPrayerSunrise(now: ZonedDateTime): ZonedDateTime {
    val sunrise = now.toLocalDate().atTime(PRAYER_SUNRISE_MINUTE / 60, 0).atZone(now.zone)
    return if (now.isBefore(sunrise)) sunrise else sunrise.plusDays(1)
}

/** Next wake: 06:00, and the usage reset when that minute is not midnight. */
internal fun nextPrayerBoundary(now: ZonedDateTime, dayStartsMinute: Int): ZonedDateTime {
    val zone = now.zone
    val today = now.toLocalDate()
    val marks = ArrayList<ZonedDateTime>()
    fun at(day: LocalDate, minute: Int) {
        val wrapped = ((minute % 1440) + 1440) % 1440
        marks.add(day.atTime(wrapped / 60, wrapped % 60).atZone(zone))
    }
    at(today, PRAYER_SUNRISE_MINUTE)
    at(today.plusDays(1), PRAYER_SUNRISE_MINUTE)
    if (dayStartsMinute <= 0) {
        marks.add(today.plusDays(1).atStartOfDay(zone))
    } else {
        at(today, dayStartsMinute)
        at(today.plusDays(1), dayStartsMinute)
    }
    return marks.filter { it.isAfter(now) }.min()
}

internal fun encodePrayer(memory: PrayerMemory): String {
    val lines = mutableListOf("v1")
    lines += "closedPrayer ${memory.closedPrayer}"
    lines += "closedReadings ${memory.closedReadings}"
    for ((id, day) in memory.missOn.entries.sortedBy { it.key }) {
        lines += "miss $id $day"
    }
    val seen = memory.seen
    if (seen != null) {
        lines += listOf(
            "seen",
            seen.liturgicalDate,
            seen.calendarDate,
            bit(seen.morning.done),
            bit(seen.morning.enabled),
            bit(seen.evening.done),
            bit(seen.evening.enabled),
            bit(seen.weekday.done),
            bit(seen.weekday.enabled),
            bit(seen.plains.done),
            bit(seen.plains.enabled),
            seen.readingsDate,
            bit(seen.readingsDone),
            nullableBit(seen.previousEveningDone),
        ).joinToString(" ")
    }
    return lines.joinToString("\n")
}

internal fun decodePrayer(text: String): PrayerMemory {
    var closedPrayer = ""
    var closedReadings = ""
    val miss = mutableMapOf<String, String>()
    var seen: SeenPrayer? = null
    for (line in text.lineSequence()) {
        val parts = line.trim().split(' ')
        when (parts.firstOrNull()) {
            "closedPrayer" -> closedPrayer = parts.getOrElse(1) { "" }
            "closedReadings" -> closedReadings = parts.getOrElse(1) { "" }
            "miss" -> if (parts.size >= 3) miss[parts[1]] = parts[2]
            "seen" -> if (parts.size >= 13) seen = seenFrom(parts)
        }
    }
    return PrayerMemory(
        seen = seen,
        closedPrayer = closedPrayer,
        closedReadings = closedReadings,
        missOn = miss,
    )
}

private fun prayerMisses(seen: SeenPrayer): Map<String, String> {
    val next = nextDate(seen.liturgicalDate)
    val missed = mutableMapOf<String, String>()
    fun note(id: String, fact: RoutineFact) {
        if (fact.enabled && !fact.done) missed[id] = next
    }
    note("morning", seen.morning)
    note("evening", seen.evening)
    note("weekday_prayers", seen.weekday)
    note("evening_plains", seen.plains)
    return missed
}

private fun liveFacts(served: ServedSnapshot, readingsDone: Boolean = served.readingsDone): List<PrayerFact> = listOf(
    PrayerFact("morning_done", boolValue = served.morning.done),
    PrayerFact("morning_enabled", boolValue = served.morning.enabled),
    PrayerFact("evening_done", boolValue = served.evening.done),
    PrayerFact("evening_enabled", boolValue = served.evening.enabled),
    PrayerFact("readings_done", boolValue = readingsDone),
    PrayerFact("readings_enabled", boolValue = true),
    PrayerFact("weekday_prayers_done", boolValue = served.weekday.done),
    PrayerFact("weekday_prayers_enabled", boolValue = served.weekday.enabled),
    PrayerFact("evening_plains_done", boolValue = served.plains.done),
    PrayerFact("evening_plains_enabled", boolValue = served.plains.enabled),
)

private fun daysSince(missOn: String?, today: LocalDate): Long {
    if (missOn.isNullOrEmpty()) return -1
    val start = runCatching { LocalDate.parse(missOn) }.getOrNull() ?: return -1
    return ChronoUnit.DAYS.between(start, today)
}

private fun resolvePreviousEveningDone(
    memory: PrayerMemory,
    served: ServedSnapshot?,
    prayer: LocalDate,
): Boolean? {
    val today = prayer.toString()
    val yesterday = prayer.minusDays(1).toString()
    if (served != null && served.liturgicalDate.isNotEmpty()) {
        if (served.liturgicalDate == today) {
            if (served.previousEveningDone != null) return served.previousEveningDone
        } else if (served.liturgicalDate == yesterday) {
            return served.evening.done
        }
    }
    val seen = memory.seen ?: return null
    return when (seen.liturgicalDate) {
        today -> seen.previousEveningDone
        yesterday -> seen.evening.done
        else -> null
    }
}

private fun nextDate(iso: String): String = LocalDate.parse(iso).plusDays(1).toString()

private fun prevDate(iso: String): String? =
    runCatching { LocalDate.parse(iso).minusDays(1).toString() }.getOrNull()

private fun bit(value: Boolean): String = if (value) "1" else "0"

private fun nullableBit(value: Boolean?): String = when (value) {
    true -> "1"
    false -> "0"
    null -> "?"
}

private fun parseNullableBit(raw: String): Boolean? = when (raw) {
    "1" -> true
    "0" -> false
    else -> null
}

private fun seenFrom(parts: List<String>): SeenPrayer = SeenPrayer(
    liturgicalDate = parts[1],
    calendarDate = parts[2],
    morning = RoutineFact(parts[3] == "1", parts[4] == "1"),
    evening = RoutineFact(parts[5] == "1", parts[6] == "1"),
    weekday = RoutineFact(parts[7] == "1", parts[8] == "1"),
    plains = RoutineFact(parts[9] == "1", parts[10] == "1"),
    readingsDate = parts[11],
    readingsDone = parts[12] == "1",
    previousEveningDone = parts.getOrNull(13)?.let(::parseNullableBit),
)
