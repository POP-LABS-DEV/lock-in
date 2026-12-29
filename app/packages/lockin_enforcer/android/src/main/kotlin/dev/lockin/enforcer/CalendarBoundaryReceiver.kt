package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Wakes the calendar reader on a timer, after unlock, and after boot. */
class CalendarBoundaryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_USER_PRESENT) {
            CalendarWatch.onUnlock(context)
            return
        }
        CalendarWatch.refresh(context)
    }

    companion object {
        const val BOUNDARY = "dev.lockin.enforcer.CALENDAR_BOUNDARY"
    }
}
