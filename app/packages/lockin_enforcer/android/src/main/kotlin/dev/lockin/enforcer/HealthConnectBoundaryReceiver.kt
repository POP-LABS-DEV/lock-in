package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Wakes the Health Connect reader on a timer, at midnight, and after boot. */
class HealthConnectBoundaryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        HealthConnectWatch.refresh(context)
    }

    companion object {
        const val BOUNDARY = "dev.lockin.enforcer.HEALTH_CONNECT_BOUNDARY"
    }
}
