package dev.lockin.enforcer

import android.content.ComponentName
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent

/**
 * Pauses media playback when a block fires.
 *
 * Uses [MediaSessionManager] with [LockinNotificationListener] when notification access is
 * granted, and falls back to permission-free [AudioManager] media pause + transient
 * [AudioManager.AUDIOFOCUS_GAIN] so audio still pauses without Device Owner or notification access.
 */
internal object MediaController {
    private const val DEBOUNCE_MS = 500L
    private const val FOCUS_HOLD_MS = 300L
    private val mainHandler = Handler(Looper.getMainLooper())
    private var lastPausePkg: String = ""
    private var lastPauseAtMs: Long = 0L

    fun pausePackage(context: Context, packageName: String, abandonFocus: Boolean = false) {
        val now = SystemClock.elapsedRealtime()
        if (packageName == lastPausePkg && now - lastPauseAtMs < DEBOUNCE_MS) return
        lastPausePkg = packageName
        lastPauseAtMs = now

        var foundSession = false
        var pausedSession = false
        try {
            val manager = context.getSystemService(MediaSessionManager::class.java)
            if (manager != null) {
                val listener = ComponentName(context, LockinNotificationListener::class.java)
                val sessions = manager.getActiveSessions(listener)
                for (controller in sessions) {
                    if (controller.packageName == packageName) {
                        foundSession = true
                        val state = controller.playbackState
                        if (state?.state == PlaybackState.STATE_PLAYING ||
                            state?.state == PlaybackState.STATE_BUFFERING
                        ) {
                            controller.transportControls.pause()
                            pausedSession = true
                        }
                    }
                }
            }
        } catch (_: SecurityException) {
            // Notification listener permission not granted — fall back to AudioManager below.
        } catch (_: Exception) {
            // Controller gone or unavailable — fall back to AudioManager below.
        }

        // If we observed the package's media session(s) and none were playing/buffering,
        // avoid repeatedly broadcasting global media pause keys and churning audio focus.
        if (foundSession && !pausedSession && !abandonFocus) return

        if (!pausedSession || abandonFocus) {
            pauseViaAudioManager(context)
        }
    }

    private fun pauseViaAudioManager(context: Context) {
        val am = context.getSystemService(AudioManager::class.java) ?: return
        try {
            val now = SystemClock.uptimeMillis()
            am.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PAUSE, 0))
            am.dispatchMediaKeyEvent(KeyEvent(now, now, KeyEvent.ACTION_UP, KeyEvent.KEYCODE_MEDIA_PAUSE, 0))
        } catch (_: Exception) {
        }
        try {
            val attrs = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build()
            val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(attrs)
                .setOnAudioFocusChangeListener { }
                .build()
            val granted = am.requestAudioFocus(request)
            if (granted == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
                mainHandler.postDelayed({
                    try {
                        am.abandonAudioFocusRequest(request)
                    } catch (_: Exception) {
                    }
                }, FOCUS_HOLD_MS)
            }
        } catch (_: Exception) {
        }
    }
}
