package dev.lockin.enforcer

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.IBinder
import dev.lockin.proto.alarm.v1.AlarmPlay
import java.io.File

/**
 * Loops [AlarmPlay] on the alarm stream until that notification is dismissed.
 * Stopping the sound does not decide, disarm, or move the next clock.
 *
 * A custom sound is the `uuid` the alarm stores, played from the copy in the
 * device-protected store. A missing or unplayable copy falls back to the
 * default alarm tone and posts a note, so an alarm never goes silent.
 */
class AlarmRingService : Service() {
    private val ringing = LinkedHashMap<String, Ring>()
    private var foregroundPlan: String? = null
    private var inForeground = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val channel = NotificationChannel(CHANNEL_ID, "Alarms", NotificationManager.IMPORTANCE_HIGH)
        channel.setSound(null, null)
        channel.enableVibration(false)
        notifications().createNotificationChannel(channel)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> stopOne(intent.getStringExtra(AlarmClocks.EXTRA_PLAN_ID).orEmpty())
            else -> startPlays(intent)
        }
        if (ringing.isEmpty()) {
            LockinNotificationHub.remove(this, alarmSource(""))
            if (inForeground) {
                stopForeground(STOP_FOREGROUND_DETACH)
                inForeground = false
            }
            foregroundPlan = null
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        for (id in ringing.keys) LockinNotificationHub.remove(this, alarmSource(id))
        for (ring in ringing.values) ring.stop()
        ringing.clear()
        super.onDestroy()
    }

    private fun startPlays(intent: Intent?) {
        val ids = intent?.getStringArrayListExtra(EXTRA_IDS).orEmpty()
        val titles = intent?.getStringArrayListExtra(EXTRA_TITLES).orEmpty()
        val bodies = intent?.getStringArrayListExtra(EXTRA_BODIES).orEmpty()
        val sounds = intent?.getStringArrayListExtra(EXTRA_SOUNDS).orEmpty()
        val volumes = intent?.getIntegerArrayListExtra(EXTRA_VOLUMES).orEmpty()
        var started = false
        for (index in ids.indices) {
            val id = ids[index]
            if (id.isEmpty()) continue
            begin(
                id,
                titles.getOrElse(index) { "" },
                bodies.getOrElse(index) { "" },
                sounds.getOrElse(index) { "" },
                volumes.getOrElse(index) { 0 },
            )
            started = true
        }
        if (!started && !inForeground) {
            startForeground(
                LockinNotificationHub.NOTIFICATION_ID,
                notification("", "", ""),
                android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            )
            inForeground = true
        }
    }

    private fun begin(id: String, title: String, body: String, soundId: String, volume: Int) {
        ringing.remove(id)?.stop()
        val ring = startTone(soundId, volume).copy(title = title, body = body)
        ringing[id] = ring
        val note = notification(id, title, body, ring.fellBack)
        if (!inForeground) {
            startForeground(
                LockinNotificationHub.NOTIFICATION_ID,
                note,
                android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            )
            inForeground = true
            foregroundPlan = id
        } else {
            if (foregroundPlan == null) foregroundPlan = id
        }
    }

    private fun stopOne(id: String) {
        if (id.isEmpty()) {
            for (ringId in ringing.keys) LockinNotificationHub.remove(this, alarmSource(ringId))
            for (ring in ringing.values) ring.stop()
            ringing.clear()
            return
        }
        ringing.remove(id)?.stop()
        LockinNotificationHub.remove(this, alarmSource(id))
        if (foregroundPlan != id) return
        val next = ringing.entries.firstOrNull()
        if (next == null) {
            foregroundPlan = null
            return
        }
        foregroundPlan = next.key
        startForeground(
            LockinNotificationHub.NOTIFICATION_ID,
            notification(next.key, next.value.title, next.value.body, next.value.fellBack),
            android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
    }

    /// The default tone, or the stored copy when [soundId] names one that plays.
    /// [Ring.fellBack] is set when a custom sound was asked for and did not play.
    private fun startTone(soundId: String, volume: Int): Ring {
        val tone = AlarmTone(this)
        tone.start(soundId, volume)
        return Ring(tone = tone, fellBack = tone.fellBack)
    }

    private fun notification(id: String, title: String, body: String, fellBack: Boolean = false): Notification {
        val detail = buildString {
            if (body.isNotEmpty()) append(body)
            if (fellBack) {
                if (isNotEmpty()) append(" · ")
                append("Saved sound missing; playing the default tone")
            }
        }
        val disarm = disarmPending(id)
        return LockinNotificationHub.post(
            context = this,
            source = alarmSource(id),
            title = if (title.isEmpty()) "Alarm" else title,
            detail = detail,
            channelId = CHANNEL_ID,
            channelName = "Alarms",
            importance = NotificationManager.IMPORTANCE_HIGH,
            priority = 100,
            foreground = true,
            ongoing = true,
            category = Notification.CATEGORY_ALARM,
            visibility = Notification.VISIBILITY_PUBLIC,
            contentIntent = disarm,
            actions = listOf(
                Notification.Action.Builder(
                    Icon.createWithResource(this, android.R.drawable.ic_lock_idle_alarm),
                    "Disarm",
                    disarm,
                ).build(),
            ),
            smallIcon = android.R.drawable.ic_lock_idle_alarm,
        )
    }

    /// Opens the unlock that disarms this alarm. The sound keeps going until
    /// that barrier passes, or until the stop task is done.
    private fun disarmPending(id: String): PendingIntent =
        NotificationHudBinder.routeIntent(this, "$DISARM_ROUTE?id=${Uri.encode(id)}")

    private fun notifications(): NotificationManager =
        getSystemService(NotificationManager::class.java)

    private fun alarmSource(id: String): String = "alarm:$id"

    private class Ring(
        val title: String = "",
        val body: String = "",
        val tone: AlarmTone? = null,
        val fellBack: Boolean = false,
    ) {
        fun copy(
            title: String = this.title,
            body: String = this.body,
            tone: AlarmTone? = this.tone,
            fellBack: Boolean = this.fellBack,
        ) = Ring(title, body, tone, fellBack)

        fun stop() {
            tone?.stop()
        }
    }

    companion object {
        private const val CHANNEL_ID = "lockin.alarm"
        private const val ACTION_STOP = "dev.lockin.enforcer.ALARM_STOP"
        private const val EXTRA_IDS = "ids"
        private const val EXTRA_TITLES = "titles"
        private const val EXTRA_BODIES = "bodies"
        private const val EXTRA_SOUNDS = "sounds"
        private const val EXTRA_VOLUMES = "volumes"

        private const val DISARM_ROUTE = "/rules/alarms/disarm"

        fun start(context: Context, plays: List<AlarmPlay>) {
            if (plays.isEmpty()) return
            val intent = Intent(context, AlarmRingService::class.java)
            intent.putStringArrayListExtra(EXTRA_IDS, ArrayList(plays.map { it.planId }))
            intent.putStringArrayListExtra(
                EXTRA_TITLES,
                ArrayList(plays.map { if (it.hasRing()) it.ring.title else "" }),
            )
            intent.putStringArrayListExtra(
                EXTRA_BODIES,
                ArrayList(plays.map { if (it.hasRing()) it.ring.body else "" }),
            )
            intent.putStringArrayListExtra(
                EXTRA_SOUNDS,
                ArrayList(plays.map { if (it.hasRing()) it.ring.soundId else "" }),
            )
            intent.putIntegerArrayListExtra(
                EXTRA_VOLUMES,
                ArrayList(plays.map { if (it.hasRing()) it.ring.volumePercent else 0 }),
            )
            context.startForegroundService(intent)
        }

        /// Stops one plan's sound and its note. Does not disarm: the alarm rings
        /// again on the next interval.
        fun stop(context: Context, planId: String) {
            if (planId.isEmpty()) return
            val intent = Intent(context, AlarmRingService::class.java)
                .setAction(ACTION_STOP)
                .setData(Uri.parse(AlarmClocks.dataUri(planId)))
                .putExtra(AlarmClocks.EXTRA_PLAN_ID, planId)
            context.startService(intent)
        }
    }
}

/**
 * Where the copied alarm sounds live. The alarm stores the `uuid`, so the
 * picked file can be deleted without bypassing the alarm.
 *
 * The naming is [addAlarmSound]'s: the audio is `<uuid>.<ext>` and the shown
 * name is the `<uuid>.name` sidecar beside it, under `alarm_sounds` in the same
 * device-protected files dir as the policy files.
 */
internal object AlarmSounds {
    const val DIR = "alarm_sounds"
    const val NAME = ".name"

    fun dir(context: Context): File =
        File(context.createDeviceProtectedStorageContext().filesDir, DIR)

    fun file(context: Context, uuid: String): File? = file(dir(context), uuid)

    /// The stored copy for [uuid] inside [dir], or null when it was deleted.
    /// The `<uuid>.name` sidecar is never a sound.
    fun file(dir: File, uuid: String): File? {
        if (uuid.isEmpty()) return null
        val stored = dir.listFiles { file ->
            val name = file.name
            name.startsWith("$uuid.") && !name.endsWith(NAME)
        }?.firstOrNull() ?: return null
        return if (stored.isFile) stored else null
    }
}
