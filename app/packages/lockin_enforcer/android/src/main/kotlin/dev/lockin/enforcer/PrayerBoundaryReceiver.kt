package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Wakes the prayer reader at 06:00, at midnight, and when Lychnikon publishes. */
class PrayerBoundaryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        if (action !in ALLOWED_ACTIONS) return
        PrayerWatch.refresh(context)
    }

    companion object {
        const val BOUNDARY = "dev.lockin.enforcer.PRAYER_BOUNDARY"
        const val PUBLISHED = "com.chrisalexanderpop.lychnikon.ACTION_PRAYER_COMPLETION_CHANGED"
        private val ALLOWED_ACTIONS = setOf(
            BOUNDARY,
            PUBLISHED,
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_TIME_CHANGED,
            Intent.ACTION_TIMEZONE_CHANGED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
        )
    }
}
