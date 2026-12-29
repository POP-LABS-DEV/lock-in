package dev.lockin.enforcer

import java.util.Locale
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/** Pure formatters for the custom notification HUD. */
internal object NotificationFormat {
    fun compactBytes(bytes: Long): String {
        if (bytes < 0L) return "0"
        val units = arrayOf("B", "K", "M", "G", "T")
        var value = bytes.toDouble()
        var unit = 0
        while (value >= 1000.0 && unit < units.lastIndex) {
            value /= 1000.0
            unit += 1
        }
        return if (unit == 0) {
            "${bytes}${units[unit]}"
        } else if (value >= 100.0) {
            String.format(Locale.US, "%.0f%s", value, units[unit])
        } else if (value >= 10.0) {
            String.format(Locale.US, "%.0f%s", value, units[unit])
        } else {
            String.format(Locale.US, "%.1f%s", value, units[unit])
        }
    }

    fun netTraffic(allowed: Long, dropped: Long): String =
        "${compactBytes(allowed)}/${compactBytes(dropped)}"

    fun durationShort(ms: Long): String {
        val total = abs(ms).coerceAtLeast(0L)
        val hours = TimeUnit.MILLISECONDS.toHours(total)
        val minutes = TimeUnit.MILLISECONDS.toMinutes(total) % 60
        return when {
            hours > 0 -> "${hours}h ${minutes}m"
            minutes > 0 -> "${minutes}m"
            else -> "<1m"
        }
    }

    fun clockMinute(minuteOfDay: Int): String {
        val clamped = ((minuteOfDay % 1440) + 1440) % 1440
        val hour = clamped / 60
        val minute = clamped % 60
        return String.format(Locale.US, "%02d:%02d", hour, minute)
    }

    fun relativeAge(ageMs: Long): String {
        val age = ageMs.coerceAtLeast(0L)
        return when {
            age < 2_000L -> "just now"
            age < 60_000L -> "${age / 1_000L}s ago"
            age < 3_600_000L -> "${age / 60_000L}m ago"
            else -> "${age / 3_600_000L}h ago"
        }
    }

    fun screenDelta(todayMs: Long, averageMs: Long): String {
        if (averageMs <= 0L) return if (todayMs <= 0L) "no history" else "today"
        val delta = todayMs - averageMs
        val pct = ((delta.toDouble() / averageMs.toDouble()) * 100.0).toInt()
        return when {
            pct > 0 -> "+$pct% vs 7d"
            pct < 0 -> "$pct% vs 7d"
            else -> "flat vs 7d"
        }
    }

    fun bedtimeLine(lightsOutMinute: Int, untilMs: Long, profileLabel: String): String {
        val clock = clockMinute(lightsOutMinute)
        val whenText = if (untilMs <= 0L) {
            "now"
        } else {
            "in ${durationShort(untilMs)}"
        }
        return if (profileLabel.isBlank()) {
            "Bedtime $clock ($whenText)"
        } else {
            "Bedtime $clock ($whenText) · $profileLabel"
        }
    }

    fun publicNetworkLabel(status: String): String {
        val lower = status.lowercase(Locale.US)
        return when {
            lower.contains("tunnel established") -> "VPN Verified"
            lower.contains("local networking") -> "Local VPN"
            lower.contains("traffic blocked") -> "VPN Blocked"
            lower.contains("dns unavailable") -> "DNS Down"
            lower.contains("reconnecting") -> "VPN Reconnecting"
            lower.contains("connecting") || lower.contains("starting") -> "VPN Starting"
            lower.contains("inactive") || lower.contains("stopping") -> "VPN Off"
            status.isBlank() || status == "Unknown" -> "VPN"
            else -> "VPN Active"
        }
    }
}
