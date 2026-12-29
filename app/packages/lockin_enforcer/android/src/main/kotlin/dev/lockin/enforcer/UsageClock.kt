package dev.lockin.enforcer

/** The same usage-day math as `local_day_at` in the policy crate. */
internal object UsageClock {
    private const val MINUTE_MS = 60_000L
    private const val DAY_MINUTES = 1_440L

    fun epoch(atUnixMs: Long, offsetMinutes: Int, dayStartsMinute: Int): Long {
        val shift = offsetMinutes.toLong() - dayStartsMinute
        return Math.floorDiv(Math.floorDiv(atUnixMs, MINUTE_MS) + shift, DAY_MINUTES)
    }

    fun dayStart(epoch: Long, offsetMinutes: Int, dayStartsMinute: Int): Long {
        return (epoch * DAY_MINUTES - (offsetMinutes - dayStartsMinute)) * MINUTE_MS
    }

    /** Monday is 1, matching `DayOfWeek` and the policy crate. */
    fun weekday(epoch: Long): Int = Math.floorMod(epoch + 3, 7).toInt() + 1

    fun weekStart(nowUnixMs: Long, offsetMinutes: Int, dayStartsMinute: Int): Long {
        val today = epoch(nowUnixMs, offsetMinutes, dayStartsMinute)
        val monday = today - (weekday(today) - 1)
        return dayStart(monday, offsetMinutes, dayStartsMinute)
    }

    fun minuteOfDay(nowUnixMs: Long, offsetMinutes: Int): Int {
        val localMinutes = Math.floorDiv(nowUnixMs, MINUTE_MS) + offsetMinutes
        return Math.floorMod(localMinutes, DAY_MINUTES).toInt()
    }

    fun calendarWeekday(nowUnixMs: Long, offsetMinutes: Int): Int {
        val localMinutes = Math.floorDiv(nowUnixMs, MINUTE_MS) + offsetMinutes
        return weekday(Math.floorDiv(localMinutes, DAY_MINUTES))
    }
}
