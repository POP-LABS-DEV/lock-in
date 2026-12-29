package dev.lockin.enforcer

import java.time.LocalDate
import java.time.temporal.ChronoUnit
import kotlin.math.roundToLong

internal const val HEALTH_EXTENSION_ID = "lock-in.extension.health_connect"

internal val healthWindows = intArrayOf(1, 3, 7, 14, 30)

internal data class DailyKcal(
    val date: LocalDate,
    val nutrition: Long = 0,
    val active: Long = 0,
    val total: Long = 0,
)

internal data class HealthFact(val id: String, val intValue: Long)

internal fun kcal(value: Double): Long = value.roundToLong()

/**
 * Trailing calendar days ending on [today], including today.
 * [workoutDates] may repeat when several sessions share a day.
 * No workout date means [days_since_workout] is -1.
 */
internal fun healthFacts(
    days: List<DailyKcal>,
    workoutDates: List<LocalDate>,
    today: LocalDate,
): List<HealthFact> {
    fun windowSum(window: Int, pick: (DailyKcal) -> Long): Long {
        val start = today.minusDays((window - 1).toLong())
        return days.sumOf { day ->
            if (day.date.isBefore(start) || day.date.isAfter(today)) 0 else pick(day)
        }
    }
    val facts = mutableListOf<HealthFact>()
    for (window in healthWindows) {
        facts += HealthFact("nutrition_kcal_${window}d", windowSum(window) { it.nutrition })
        facts += HealthFact("active_kcal_${window}d", windowSum(window) { it.active })
        facts += HealthFact("total_kcal_${window}d", windowSum(window) { it.total })
    }
    val latest = workoutDates.filter { !it.isAfter(today) }.maxOrNull()
    val since = if (latest == null) -1L else ChronoUnit.DAYS.between(latest, today)
    facts += HealthFact("days_since_workout", since)
    for (window in intArrayOf(7, 14, 30)) {
        val start = today.minusDays((window - 1).toLong())
        val count = workoutDates.count { !it.isBefore(start) && !it.isAfter(today) }
        facts += HealthFact("workouts_${window}d", count.toLong())
    }
    return facts
}
