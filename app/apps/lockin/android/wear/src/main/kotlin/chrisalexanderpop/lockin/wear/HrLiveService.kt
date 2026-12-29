package chrisalexanderpop.lockin.wear

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder

/** Keeps the heart-rate sensor on after the watch screen turns off. */
class HrLiveService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startForeground(NOTE_ID, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_HEALTH)
        WearHr.attach(this)
        return START_STICKY
    }

    override fun onDestroy() {
        WearHr.detach(this)
        super.onDestroy()
    }

    private fun note(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Heart rate", NotificationManager.IMPORTANCE_MIN),
        )
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_mark)
            .setContentTitle("Heart rate")
            .setContentText("Lock-In is reading your heart rate")
            .build()
    }

    private companion object {
        const val NOTE_ID = 7
        const val CHANNEL = "hr"
    }
}
