package dev.lockin.enforcer

import android.content.ComponentName
import android.content.Context
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Active sessions for [VideoSample] and [MediaUsageMeter].
 * Uses [LockinNotificationListener] as the session listener component so
 * Android returns active sessions whenever notification access is granted.
 */
internal object MediaSessions {
    private const val TAG = "LockinMediaSessions"
    private val warnedDenied = AtomicBoolean(false)

    fun active(context: Context): List<Playback> {
        return try {
            val manager = context.getSystemService(MediaSessionManager::class.java) ?: return emptyList()
            val listener = ComponentName(context, LockinNotificationListener::class.java)
            val sessions = manager.getActiveSessions(listener)
            warnedDenied.set(false)
            sessions.map { controller ->
                Playback(
                    packageName = controller.packageName.orEmpty(),
                    playing = controller.playbackState?.state == PlaybackState.STATE_PLAYING,
                )
            }
        } catch (_: SecurityException) {
            if (warnedDenied.compareAndSet(false, true)) {
                Log.w(TAG, "Notification access not granted; active media sessions unavailable")
            }
            emptyList()
        } catch (_: IllegalArgumentException) {
            emptyList()
        }
    }
}
