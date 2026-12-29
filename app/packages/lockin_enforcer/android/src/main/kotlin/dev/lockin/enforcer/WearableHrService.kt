package dev.lockin.enforcer

import android.app.Service
import android.content.Intent
import android.os.IBinder
import dev.lockin.wear.HrFrame
import dev.lockin.wear.WearLinkHost

/** Receives heart-rate frames from the paired watch over Bluetooth. */
class WearableHrService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        WearLinkHost.onHr = { bytes ->
            val sample = HrFrame.decode(bytes)
            if (sample != null) WearableWatch.onSample(this, sample)
        }
        WearLinkHost.start(this)
        return START_STICKY
    }

    override fun onDestroy() {
        WearLinkHost.stop()
        super.onDestroy()
    }
}
