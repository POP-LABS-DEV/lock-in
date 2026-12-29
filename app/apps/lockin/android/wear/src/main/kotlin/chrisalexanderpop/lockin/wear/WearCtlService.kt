package chrisalexanderpop.lockin.wear

import android.app.Service
import android.content.Intent
import android.os.IBinder
import dev.lockin.wear.WearLinkClient

/** Starts or stops passive heart rate when the phone asks over Bluetooth. */
class WearCtlService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        WearLinkClient.onStart = { WearHr.start(this) }
        WearLinkClient.onStop = { WearHr.stop(this) }
        WearLinkClient.start(this)
        return START_STICKY
    }

    override fun onDestroy() {
        WearLinkClient.stop()
        super.onDestroy()
    }
}
