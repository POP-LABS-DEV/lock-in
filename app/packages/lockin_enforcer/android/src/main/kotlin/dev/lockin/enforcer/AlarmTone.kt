package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.database.ContentObserver
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.os.Handler
import android.os.Looper
import android.provider.Settings

/// 0 and anything outside 1..100 is full volume. A plan saved before the
/// setting existed stays loud.
internal fun alarmStreamLevel(max: Int, percent: Int): Int {
    if (max <= 0) return 0
    val level = if (percent in 1..100) percent else 100
    return ((max.toLong() * level) / 100).toInt().coerceIn(1, max)
}

internal fun alarmGain(percent: Int): Float {
    val level = if (percent in 1..100) percent else 100
    return level / 100f
}

private fun alarmAttributes(): AudioAttributes =
    AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_ALARM)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()

/**
 * One looping tone on the alarm stream, at [alarmGain]. A missing custom
 * sound plays the default tone and sets [fellBack].
 */
internal class AlarmTone(context: Context) {
    private val app = context.applicationContext
    private var player: MediaPlayer? = null
    private var held = false

    var fellBack: Boolean = false
        private set

    fun start(soundId: String, volumePercent: Int): Boolean {
        stop()
        val gain = alarmGain(volumePercent)
        val custom = if (soundId.isEmpty()) null else playFile(soundId)
        val playing = custom ?: playDefault()
        if (playing == null) return false
        fellBack = custom == null && soundId.isNotEmpty()
        player = playing
        val pinned = AlarmVolumePin.hold(app, volumePercent)
        held = true
        val played = if (pinned) 1f else gain
        playing.setVolume(played, played)
        return true
    }

    fun stop() {
        player?.let {
            runCatching { it.stop() }
            it.release()
        }
        player = null
        fellBack = false
        if (held) {
            AlarmVolumePin.release()
            held = false
        }
    }

    private fun playFile(soundId: String): MediaPlayer? {
        val file = AlarmSounds.file(app, soundId) ?: return null
        if (!file.isFile) return null
        return play { setDataSource(file.absolutePath) }
    }

    private fun playDefault(): MediaPlayer? {
        val uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_ALARM) ?: return null
        return play { setDataSource(app, uri) }
    }

    private fun play(source: MediaPlayer.() -> Unit): MediaPlayer? {
        val created = MediaPlayer()
        return try {
            created.setAudioAttributes(alarmAttributes())
            created.source()
            created.isLooping = true
            created.prepare()
            created.start()
            created
        } catch (_: Exception) {
            created.release()
            null
        }
    }
}

/**
 * Holds STREAM_ALARM at the alarm's own percent of maximum while any tone is
 * playing, then puts the previous level back. Volume keys cannot move it.
 *
 * shortcut: watches STREAM_ALARM only, upgrade if a phone routes this playback
 * through another stream.
 */
internal object AlarmVolumePin {
    private const val VOLUME_CHANGED = "android.media.VOLUME_CHANGED_ACTION"
    private const val EXTRA_STREAM = "android.media.EXTRA_VOLUME_STREAM_TYPE"

    private var holders = 0
    private var saved = -1
    private var targetPercent = 100
    private var pinning = false
    private var audio: AudioManager? = null
    private var focus: AudioFocusRequest? = null
    private var observer: ContentObserver? = null
    private var receiver: BroadcastReceiver? = null
    private var app: Context? = null

    fun hold(context: Context, percent: Int): Boolean {
        targetPercent = percent
        if (holders == 0) {
            val application = context.applicationContext
            val manager = application.getSystemService(AudioManager::class.java)
            app = application
            audio = manager
            saved = manager.getStreamVolume(AudioManager.STREAM_ALARM)
            val watch = object : ContentObserver(Handler(Looper.getMainLooper())) {
                override fun onChange(selfChange: Boolean) {
                    pin()
                }
            }
            observer = watch
            application.contentResolver.registerContentObserver(
                Settings.System.CONTENT_URI,
                true,
                watch,
            )
            val volumeKeys = object : BroadcastReceiver() {
                override fun onReceive(context: Context?, intent: Intent?) {
                    val stream = intent?.getIntExtra(EXTRA_STREAM, -1) ?: -1
                    if (stream == AudioManager.STREAM_ALARM || stream == -1) pin()
                }
            }
            receiver = volumeKeys
            runCatching {
                application.registerReceiver(
                    volumeKeys,
                    IntentFilter(VOLUME_CHANGED),
                    Context.RECEIVER_EXPORTED,
                )
            }.onFailure {
                receiver = null
            }
            val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(alarmAttributes())
                .setOnAudioFocusChangeListener { }
                .build()
            focus = request
            manager.requestAudioFocus(request)
        }
        holders += 1
        return pin()
    }

    fun release() {
        if (holders == 0) return
        holders -= 1
        if (holders > 0) return
        val application = app
        val watch = observer
        if (application != null && watch != null) {
            application.contentResolver.unregisterContentObserver(watch)
        }
        val volumeKeys = receiver
        if (application != null && volumeKeys != null) {
            runCatching { application.unregisterReceiver(volumeKeys) }
        }
        val manager = audio
        val request = focus
        val previous = saved
        observer = null
        receiver = null
        focus = null
        audio = null
        app = null
        saved = -1
        targetPercent = 100
        if (manager != null && request != null) {
            manager.abandonAudioFocusRequest(request)
        }
        if (manager != null && previous >= 0) {
            manager.setStreamVolume(AudioManager.STREAM_ALARM, previous, 0)
        }
    }

    private fun pin(): Boolean {
        if (pinning || holders == 0) return true
        val manager = audio ?: return false
        pinning = true
        return try {
            val max = manager.getStreamMaxVolume(AudioManager.STREAM_ALARM)
            val level = alarmStreamLevel(max, targetPercent)
            if (manager.getStreamVolume(AudioManager.STREAM_ALARM) != level) {
                manager.setStreamVolume(AudioManager.STREAM_ALARM, level, 0)
            }
            true
        } catch (_: SecurityException) {
            false
        } finally {
            pinning = false
        }
    }
}
