package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class WearableBoundaryReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        WearableWatch.refresh(context)
    }

    companion object {
        const val BOUNDARY = "dev.lockin.enforcer.WEARABLE_BOUNDARY"
    }
}
