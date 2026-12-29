package dev.lockin.enforcer

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Handler
import android.os.IBinder
import android.os.Looper

/**
 * Downloads Marqo, Freepik, and the figure file off the UI thread.
 * The status bar shows progress. The pack is stored only after every file checks out.
 */
internal object AdultDownload {
    const val VARIANT = "variant"
    const val MANIFEST = "manifest"
    const val CONFIG = "config"

    var onInstalled: ((ByteArray) -> Unit)? = null

    fun start(context: Context, variant: String, manifest: ByteArray, config: ByteArray) {
        val intent = Intent(context, AdultDownloadService::class.java)
            .putExtra(VARIANT, variant)
            .putExtra(MANIFEST, manifest)
            .putExtra(CONFIG, config)
        context.startForegroundService(intent)
    }
}

internal class AdultDownloadService : Service() {
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var activeVariant: String? = null
    private var latestStart = 0
    private var lastNotifyMs = 0L
    private var lastLabel = ""

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        latestStart = startId
        val variant = intent?.getStringExtra(AdultDownload.VARIANT).orEmpty()
        if (activeVariant == variant) return START_NOT_STICKY
        activeVariant = variant
        val note = note("Starting the model download", 0, 0, ongoing = true)
        startForeground(
            LockinNotificationHub.NOTIFICATION_ID,
            note,
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
        val manifest = intent?.getByteArrayExtra(AdultDownload.MANIFEST) ?: ByteArray(0)
        val config = intent?.getByteArrayExtra(AdultDownload.CONFIG) ?: ByteArray(0)
        val models = ScreenModels.get(this)
        val request = ExplicitInstall(
            progress = { label, written, total ->
                if (activeVariant == variant) show(label, written, total)
            },
        ) { result ->
            if (activeVariant != variant) return@ExplicitInstall
            val message = result.error ?: try {
                val merged = installStoredExtension(this, manifest, config, System.currentTimeMillis())
                models.prune(variant)
                AdultDownload.onInstalled?.invoke(merged)
                if (result.optionalError == null) "Adult screen check is installed."
                else "Adult screen check is installed. Category matching unavailable: ${result.optionalError}"
            } catch (failure: Exception) {
                failure.message ?: "The model could not be installed."
            }
            main.post {
                if (activeVariant == variant) {
                    activeVariant = null
                    finish(message)
                }
            }
        }
        models.worker.explicit(variant, request)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        activeVariant = null
        super.onDestroy()
    }

    private fun show(label: String, written: Long, total: Long) {
        val now = android.os.SystemClock.elapsedRealtime()
        val stageChanged = label != lastLabel
        val done = total > 0 && written >= total
        if (!stageChanged && !done && now - lastNotifyMs < 500L) return
        lastLabel = label
        lastNotifyMs = now
        note(label, written, total, ongoing = true)
    }

    private fun finish(text: String) {
        note(text, 0, 0, ongoing = false)
        stopForeground(STOP_FOREGROUND_DETACH)
        stopSelf(latestStart)
    }

    private fun note(text: String, written: Long, total: Long, ongoing: Boolean): android.app.Notification {
        val known = total > 0
        val progress = if (known) ((written * 100) / total).toInt().coerceIn(0, 100) else 0
        return LockinNotificationHub.post(
            context = this,
            source = SOURCE,
            title = "Adult screen check",
            detail = text,
            channelId = CHANNEL,
            channelName = "Model download",
            importance = android.app.NotificationManager.IMPORTANCE_LOW,
            priority = 50,
            foreground = ongoing,
            ongoing = ongoing,
            progress = if (known) progress else null,
            indeterminate = ongoing && !known,
            smallIcon = android.R.drawable.stat_sys_download,
        )
    }

    private companion object {
        const val CHANNEL = "model-download"
        const val SOURCE = "model-download"
    }
}
