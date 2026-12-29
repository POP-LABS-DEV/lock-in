package dev.lockin.enforcer

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test

class HealthConnectFactsTest {
    private val today = LocalDate.parse("2026-11-20")

    @Test
    fun trailingDaysIncludeTodayAndLeaveOlderDaysOut() {
        val days = listOf(
            DailyKcal(today, nutrition = 1800, active = 400, total = 2200),
            DailyKcal(today.minusDays(6), nutrition = 2000, active = 100, total = 2100),
            DailyKcal(today.minusDays(7), nutrition = 9000, active = 0, total = 9000),
        )
        val facts = healthFacts(days, listOf(today.minusDays(2), today), today).associate { it.id to it.intValue }

        assertEquals(1800L, facts["nutrition_kcal_1d"])
        assertEquals(3800L, facts["nutrition_kcal_7d"])
        assertEquals(12800L, facts["nutrition_kcal_14d"])
        assertEquals(500L, facts["active_kcal_7d"])
        assertEquals(4300L, facts["total_kcal_7d"])
        assertEquals(0L, facts["days_since_workout"])
        assertEquals(2L, facts["workouts_7d"])
    }

    @Test
    fun noWorkoutInTheWindowIsMinusOne() {
        val facts = healthFacts(emptyList(), emptyList(), today).associate { it.id to it.intValue }
        assertEquals(-1L, facts["days_since_workout"])
        assertEquals(0L, facts["nutrition_kcal_30d"])
        assertEquals(0L, facts["workouts_30d"])
    }

    @Test
    fun daysSinceCountsCalendarDays() {
        val facts = healthFacts(emptyList(), listOf(today.minusDays(4)), today)
        assertEquals(4L, facts.single { it.id == "days_since_workout" }.intValue)
        assertEquals(1L, facts.single { it.id == "workouts_7d" }.intValue)
        assertEquals(1L, facts.single { it.id == "workouts_14d" }.intValue)
    }
}
