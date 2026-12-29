package dev.lockin.enforcer

import kotlin.math.max

internal const val DRIVING_EXTENSION_ID = "lock-in.extension.driving"

/** Defaults when DrivingConfig fields are 0 / missing. */
internal data class DrivingSettings(
    val capKmh: Int = 120,
    val graceKmh: Int = 10,
    val warnHoldS: Int = 8,
    val punishHoldS: Int = 20,
    val coolS: Int = 30,
    val tripOnKmh: Int = 25,
    val tripOffKmh: Int = 5,
    val tripOffMinutes: Int = 3,
    val liveLimits: Boolean = false,
    /** 0 unset, 1 driving, 2 not driving */
    val manualTrip: Int = 0,
    val passengerMode: Boolean = false,
    val packId: String = "",
)

internal data class DrivingFix(
    val speedKmh: Double,
    val accuracyM: Float,
    val speedAccuracyMps: Float?,
    val ageMs: Long,
    val hasSpeed: Boolean,
    val latitude: Double? = null,
    val longitude: Double? = null,
    val bearingDeg: Float? = null,
)

internal data class DrivingTick(
    val gpsOk: Boolean,
    val speedKmh: Int,
    val tripActive: Boolean,
    val limitKmh: Int,
    val limitKnown: Boolean,
    val overCapForS: Int,
    val overLimitByKmh: Int,
    val overLimitForS: Int,
    /** Seconds continuously below trip_off while a trip was active. */
    val belowTripOffForS: Int,
)

internal data class DrivingHoldState(
    val tripActive: Boolean = false,
    val overCapForS: Int = 0,
    val overLimitForS: Int = 0,
    val belowTripOffForS: Int = 0,
    val smoothedSpeedKmh: Double = 0.0,
)

internal fun fixTrusted(fix: DrivingFix): Boolean {
    if (!fix.hasSpeed) return false
    if (fix.ageMs > 3_000L) return false
    if (fix.accuracyM > 25f) return false
    val speedAcc = fix.speedAccuracyMps
    if (speedAcc != null && speedAcc > 2f) return false
    return true
}

internal fun smoothSpeed(previous: Double, sample: Double, alpha: Double = 0.35): Double {
    if (previous <= 0.0) return sample
    return previous * (1.0 - alpha) + sample * alpha
}

/**
 * One sample step. [dtS] is elapsed seconds since the last trusted tick (clamped).
 * Passenger mode zeros over-timers. Bad GPS fails open (does not grow over-timers).
 * Stub: distracted signals stay 0 outside this function.
 */
internal fun drivingTick(
    settings: DrivingSettings,
    state: DrivingHoldState,
    fix: DrivingFix?,
    limitKmh: Int?,
    dtS: Int,
): Pair<DrivingHoldState, DrivingTick> {
    val step = dtS.coerceIn(0, 5)
    val trusted = fix != null && fixTrusted(fix)
    val rawSpeed = if (trusted) fix!!.speedKmh else 0.0
    val smoothed = if (trusted) {
        val next = smoothSpeed(state.smoothedSpeedKmh, rawSpeed)
        if (next < 1.5 && rawSpeed < 1.5) 0.0 else next
    } else {
        state.smoothedSpeedKmh
    }
    val speedInt = if (trusted) smoothed.toInt().coerceAtLeast(0) else 0

    var trip = when (settings.manualTrip) {
        1 -> true
        2 -> false
        else -> state.tripActive
    }
    var below = state.belowTripOffForS
    if (settings.manualTrip == 0 && trusted) {
        if (!trip && speedInt >= settings.tripOnKmh) {
            trip = true
            below = 0
        } else if (trip) {
            if (speedInt <= settings.tripOffKmh) {
                below += step
                if (below >= settings.tripOffMinutes * 60) {
                    trip = false
                    below = 0
                }
            } else {
                below = 0
            }
        }
    } else if (settings.manualTrip != 0) {
        below = 0
    }

    val known = limitKmh != null && limitKmh > 0
    val limit = if (known) limitKmh!! else 0
    val overBy = if (known && trusted) max(0, speedInt - limit - settings.graceKmh) else 0
    val overCap = if (trusted) max(0, speedInt - settings.capKmh - settings.graceKmh) else 0

    var overCapFor = state.overCapForS
    var overLimitFor = state.overLimitForS
    if (settings.passengerMode || !trusted) {
        // Fail open / stub passenger: do not accumulate punish time.
        overCapFor = 0
        overLimitFor = 0
    } else {
        overCapFor = if (overCap > 0) overCapFor + step else 0
        overLimitFor = if (overBy > 0) overLimitFor + step else 0
    }

    val next = DrivingHoldState(
        tripActive = trip,
        overCapForS = overCapFor,
        overLimitForS = overLimitFor,
        belowTripOffForS = below,
        smoothedSpeedKmh = if (trusted) smoothed else state.smoothedSpeedKmh,
    )
    val tick = DrivingTick(
        gpsOk = trusted,
        speedKmh = speedInt,
        tripActive = trip,
        limitKmh = limit,
        limitKnown = known,
        overCapForS = overCapFor,
        overLimitByKmh = overBy,
        overLimitForS = overLimitFor,
        belowTripOffForS = below,
    )
    return next to tick
}
