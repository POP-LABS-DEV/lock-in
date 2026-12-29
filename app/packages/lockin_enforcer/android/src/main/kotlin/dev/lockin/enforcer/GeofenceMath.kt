package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.Place
import kotlin.math.asin
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

const val CONTEXT_EXTENSION_ID = "lockin.builtin.context"
const val SIGNAL_INSIDE_PLACE = "inside_place"
const val SIGNAL_PLACE_DWELL_MINUTES_TODAY = "place_dwell_minutes_today"
const val SIGNAL_NETWORK_CONNECTED = "network_connected"
const val SIGNAL_UNKNOWN_WIFI = "unknown_wifi"
const val SIGNAL_NETWORK_OFFLINE = "network_offline"
const val SIGNAL_BLUETOOTH_CONNECTED = "bluetooth_connected"

internal const val CELLULAR_ANY_ID = "cellular:any"
internal const val DEFAULT_PLACE_RADIUS_METERS = 200
internal const val MIN_PLACE_RADIUS_METERS = 50
internal const val MAX_PLACE_RADIUS_METERS = 5000

private const val EARTH_RADIUS_METERS = 6_371_000.0
private const val MINUTE_MS = 60_000L
private const val DAY_MINUTES = 1440L
private const val DEFAULT_MAX_DWELL_TICK_MS = 5 * MINUTE_MS

/** Pure haversine distance in meters between two WGS84 coordinates. */
internal fun haversineMeters(lat1: Double, lon1: Double, lat2: Double, lon2: Double): Double {
    val dLat = Math.toRadians(lat2 - lat1)
    val dLon = Math.toRadians(lon2 - lon1)
    val rLat1 = Math.toRadians(lat1)
    val rLat2 = Math.toRadians(lat2)
    val a = sin(dLat / 2.0).pow(2) + cos(rLat1) * cos(rLat2) * sin(dLon / 2.0).pow(2)
    val c = 2.0 * asin(sqrt(a.coerceIn(0.0, 1.0)))
    return EARTH_RADIUS_METERS * c
}

/**
 * Conservative geofence check matching v1: accuracy is added to distance so a
 * coarse/noisy GPS fix does not false-positive as inside a place.
 */
internal fun isInsidePlace(
    place: Place,
    latitude: Double,
    longitude: Double,
    accuracyMeters: Float,
): Boolean {
    if (place.radiusMeters <= 0) return false
    val dist = haversineMeters(latitude, longitude, place.latitude, place.longitude)
    val buffer = accuracyMeters.coerceAtLeast(0f).toDouble()
    return dist + buffer < place.radiusMeters.toDouble()
}

/** Usage day bucket key aligned with [dayStartsMinute] in local time. */
internal fun usageDayKey(nowUnixMs: Long, utcOffsetMinutes: Int, dayStartsMinute: Int): Long {
    val localMinutes = Math.floorDiv(nowUnixMs, MINUTE_MS) + utcOffsetMinutes.toLong()
    val shifted = localMinutes - dayStartsMinute.coerceIn(0, 1439).toLong()
    return Math.floorDiv(shifted, DAY_MINUTES)
}

/**
 * On-device daily dwell accumulator per saved place. Never synced off-device.
 * Resets cleanly whenever [usageDayKey] advances past [dayKey].
 */
internal data class PlaceDwellState(
    val dayKey: Long = Long.MIN_VALUE,
    val lastTickUnixMs: Long = 0L,
    val dwellMsByPlace: Map<String, Long> = emptyMap(),
) {
    fun minutesFor(placeId: String): Long = (dwellMsByPlace[placeId] ?: 0L) / MINUTE_MS

    fun recordTick(
        insidePlaceIds: Set<String>,
        nowUnixMs: Long,
        utcOffsetMinutes: Int,
        dayStartsMinute: Int,
        maxTickMs: Long = DEFAULT_MAX_DWELL_TICK_MS,
    ): PlaceDwellState {
        val currentDay = usageDayKey(nowUnixMs, utcOffsetMinutes, dayStartsMinute)
        if (dayKey != currentDay) {
            return PlaceDwellState(
                dayKey = currentDay,
                lastTickUnixMs = nowUnixMs,
                dwellMsByPlace = emptyMap(),
            )
        }
        val elapsed = if (lastTickUnixMs in 1 until nowUnixMs) {
            (nowUnixMs - lastTickUnixMs).coerceAtMost(maxTickMs)
        } else {
            0L
        }
        if (elapsed <= 0L || insidePlaceIds.isEmpty()) {
            return copy(lastTickUnixMs = nowUnixMs)
        }
        val updated = dwellMsByPlace.toMutableMap()
        for (id in insidePlaceIds) {
            updated[id] = (updated[id] ?: 0L) + elapsed
        }
        return copy(lastTickUnixMs = nowUnixMs, dwellMsByPlace = updated)
    }

    fun encode(): String = buildString {
        appendLine("$dayKey,$lastTickUnixMs")
        for ((id, ms) in dwellMsByPlace.toSortedMap()) {
            if (id.isNotBlank() && ms > 0L) {
                appendLine("$id=$ms")
            }
        }
    }

    companion object {
        fun decode(raw: String): PlaceDwellState {
            val lines = raw.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.toList()
            if (lines.isEmpty()) return PlaceDwellState()
            val header = lines.first().split(',')
            val day = header.getOrNull(0)?.toLongOrNull() ?: return PlaceDwellState()
            val tick = header.getOrNull(1)?.toLongOrNull() ?: 0L
            val map = LinkedHashMap<String, Long>()
            for (line in lines.drop(1)) {
                val eq = line.indexOf('=')
                if (eq <= 0) continue
                val id = line.substring(0, eq)
                val ms = line.substring(eq + 1).toLongOrNull() ?: continue
                if (ms > 0L) map[id] = ms
            }
            return PlaceDwellState(dayKey = day, lastTickUnixMs = tick, dwellMsByPlace = map)
        }
    }
}

/** Strips surrounding quotes and rejects blank or Android's `<unknown ssid>` sentinel. */
internal fun normalizeWifiSsid(raw: String?): String? {
    if (raw.isNullOrBlank()) return null
    val trimmed = raw.trim().removeSurrounding("\"")
    if (trimmed.isBlank() || trimmed.equals("<unknown ssid>", ignoreCase = true)) return null
    return trimmed
}

internal fun wifiNetworkId(ssid: String): String = "wifi:${ssid.trim()}"

internal fun cellularSubscriptionId(subId: Int): String = "cellular:$subId"

internal fun bluetoothDeviceId(address: String): String = "bt:${address.trim().uppercase()}"
