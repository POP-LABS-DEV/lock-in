package dev.lockin.enforcer

import android.content.Context
import android.util.Log

/**
 * Driving warn path — observe-only: log would-be cues, do not tone/vibrate/notify.
 * Restore playCue + LockinNotificationHub.post when detection is validated.
 */
internal object DrivingWarn {
    private const val TAG = "LockinDrivingWarn"

    fun onSignalsMaybe(context: Context?, settings: DrivingSettings) {
        if (context == null) return
        if (settings.passengerMode) return
        val signals = DrivingWatch.current()
        if (signals.isEmpty()) return
        val overCap = signals.firstOrNull { it.signalId == "over_cap_for_s" }?.value?.intValue ?: 0
        val overLimit = signals.firstOrNull { it.signalId == "over_limit_for_s" }?.value?.intValue ?: 0
        val trip = signals.firstOrNull { it.signalId == "trip_active" }?.value?.boolValue == true
        val shouldWarn = overCap >= settings.warnHoldS || overLimit >= settings.warnHoldS
        if (!shouldWarn) return
        val now = System.currentTimeMillis()
        val coolMs = settings.coolS.coerceAtLeast(1) * 1000L
        val sinceWarn = now - DrivingWatch.lastWarnAtMs()
        if (sinceWarn < coolMs) {
            DrivingObserveLog.line(
                "would_warn suppressed cool remaining_ms=${coolMs - sinceWarn} " +
                    "over_cap_for_s=$overCap over_limit_for_s=$overLimit trip=$trip",
            )
            return
        }
        DrivingWatch.markWarned(now)
        val msg =
            "would_warn over_cap_for_s=$overCap over_limit_for_s=$overLimit " +
                "trip=$trip warn_hold_s=${settings.warnHoldS} cool_s=${settings.coolS} " +
                "(observe-only: no tone/vibrate/notif)"
        Log.i(TAG, msg)
        DrivingObserveLog.line(msg)
        // Soft punish ladder still skipped during observe-only; reconsider left off intentionally.
    }
}
