package dev.lockin.enforcer

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.widget.RemoteViews

/** Owns the one Lock-In notification slot and arbitrates concurrent producers. */
object LockinNotificationHub {
    const val NOTIFICATION_ID = 701
    const val DISMISS_ACTION = "dev.lockin.enforcer.NOTIFICATION_DISMISSED"
    private const val DISMISS_SOURCE = "source"
    private val slot = NotificationSlot<Notification>()
    private var nextRefreshMs = 0L

    internal data class Entry(
        val source: String,
        val priority: Int,
        val title: String,
        val detail: String,
        val channelId: String,
        val channelName: String,
        val importance: Int,
        val foreground: Boolean,
        val ongoing: Boolean,
        val category: String?,
        val visibility: Int?,
        val contentIntent: PendingIntent?,
        val deleteIntent: PendingIntent?,
        val progress: Int?,
        val indeterminate: Boolean,
        val actions: List<Notification.Action>,
        val smallIcon: Int,
    )

    fun noteNetworkStatus(status: String) {
        NotificationTelemetryStore.noteNetworkStatus(status)
    }

    fun noteSessionStart() {
        NotificationTelemetryStore.noteSessionStart()
    }

    @Synchronized
    fun post(
        context: Context,
        source: String,
        title: String,
        detail: String,
        channelId: String = "lockin.notice",
        channelName: String = "Lock-In",
        importance: Int = NotificationManager.IMPORTANCE_DEFAULT,
        priority: Int = 10,
        foreground: Boolean = false,
        ongoing: Boolean = false,
        category: String? = null,
        visibility: Int? = null,
        contentIntent: PendingIntent? = null,
        deleteIntent: PendingIntent? = null,
        progress: Int? = null,
        indeterminate: Boolean = false,
        actions: List<Notification.Action> = emptyList(),
        smallIcon: Int = android.R.drawable.ic_lock_idle_lock,
    ): Notification {
        if (source == "vpn") NotificationTelemetryStore.noteNetworkStatus(title)
        val changed = slot.put(Entry(
            source, priority, title, detail, channelId, channelName,
            importance, foreground, ongoing, category, visibility, contentIntent, deleteIntent, progress,
            indeterminate, actions.toList(), smallIcon,
        ))
        val now = SystemClock.elapsedRealtime()
        // Do not collect usage, vault or network facts while holding the slot or on
        // the main thread. A steady stream of identical VPN polls still updates KPIs.
        if (changed || now >= nextRefreshMs) {
            nextRefreshMs = now + 30_000L
            NotificationTelemetryStore.requestRefresh(context)
        }
        return render(context, checkNotNull(slot.frame()))
    }

    @Synchronized
    fun remove(context: Context, source: String) {
        if (!slot.remove(source)) return
        val frame = slot.frame()
        if (frame == null) clear(context) else render(context, frame)
    }

    @Synchronized
    fun clear(context: Context) {
        slot.clear()
        context.getSystemService(NotificationManager::class.java)?.cancel(NOTIFICATION_ID)
    }

    @Synchronized
    fun current(context: Context): Notification {
        val frame = slot.frame() ?: return Notification.Builder(context, "lockin.notice")
            .setSmallIcon(android.R.drawable.ic_lock_idle_lock)
            .setContentTitle("Lock-In")
            .setContentText("Protection is ready")
            .build()
        return build(context, frame, NotificationTelemetryStore.current())
    }

    @Synchronized
    fun repaint(context: Context) {
        render(context, slot.frame() ?: return)
    }

    private fun render(context: Context, frame: NotificationSlot.Frame): Notification {
        val telemetry = NotificationTelemetryStore.current()
        return slot.publish(frame, telemetry, System.currentTimeMillis()) {
            val selected = frame.selected
            val manager = checkNotNull(context.getSystemService(NotificationManager::class.java))
            val channel = NotificationChannel(selected.channelId, selected.channelName, selected.importance)
            if (selected.channelId == "lockin_bedtime") channel.setSound(null, null)
            manager.createNotificationChannel(channel)
            val notification = build(context, frame, telemetry)
            manager.notify(NOTIFICATION_ID, notification)
            notification
        }
    }

    private fun build(
        context: Context,
        frame: NotificationSlot.Frame,
        telemetry: NotificationTelemetry,
    ): Notification {
        val (selected, ongoing, alertCard, limitCard) = frame
        val alarm = selected.source.startsWith("alarm:")
        val selectedCard = NotificationHudBinder.Card(
            selected.source, selected.title, selected.detail, selected.progress, selected.indeterminate,
        )
        val compact = RemoteViews(context.packageName, R.layout.lockin_notification_compact)
        NotificationHudBinder.bindCompact(context, compact, telemetry, selectedCard, alarm, alertCard)
        val expanded = RemoteViews(context.packageName, R.layout.lockin_notification_expanded)
        NotificationHudBinder.bindExpanded(
            context, expanded, telemetry, selectedCard, alarm, alertCard, limitCard,
        )
        val publicCompact = RemoteViews(context.packageName, R.layout.lockin_notification_public_compact)
        NotificationHudBinder.bindPublicCompact(publicCompact, telemetry)
        val publicExpanded = RemoteViews(context.packageName, R.layout.lockin_notification_public_expanded)
        NotificationHudBinder.bindPublicExpanded(context, publicExpanded, telemetry)
        val public = Notification.Builder(context, selected.channelId)
            .setSmallIcon(selected.smallIcon)
            .setColor(0xffe8c4a2.toInt())
            .setContentTitle(NotificationHudBinder.publicTitle(telemetry))
            .setContentText(NotificationHudBinder.publicDetail(telemetry))
            .setStyle(Notification.DecoratedCustomViewStyle())
            .setCustomContentView(publicCompact)
            .setCustomBigContentView(publicExpanded)
            .setOngoing(ongoing)
            .setOnlyAlertOnce(true)
            .build()
        val dismiss = Intent(context, LockinNotificationDismissReceiver::class.java)
            .setAction(DISMISS_ACTION)
            .setData(Uri.parse("lockin://notification/${Uri.encode(selected.source)}"))
            .putExtra(DISMISS_SOURCE, selected.source)
        val deleteIntent = PendingIntent.getBroadcast(
            context,
            selected.source.hashCode(),
            dismiss,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = Notification.Builder(context, selected.channelId)
            .setSmallIcon(selected.smallIcon)
            .setColor(0xffe8c4a2.toInt())
            .setCategory(selected.category)
            .setVisibility(selected.visibility ?: Notification.VISIBILITY_PRIVATE)
            .setContentTitle(selected.title)
            .setContentText(selected.detail)
            .setStyle(Notification.DecoratedCustomViewStyle())
            .setCustomContentView(compact)
            .setCustomBigContentView(expanded)
            .setContentIntent(selected.contentIntent ?: NotificationHudBinder.routeIntent(context, "/"))
            .setDeleteIntent(selected.deleteIntent ?: deleteIntent)
            .setOngoing(ongoing)
            .setAutoCancel(!ongoing)
            .setOnlyAlertOnce(true)
            .setPublicVersion(public)
        if (selected.actions.isNotEmpty()) {
            selected.actions.forEach(builder::addAction)
        } else if (!alarm) {
            defaultActions(context).forEach(builder::addAction)
        }
        if (selected.progress != null) {
            builder.setProgress(100, selected.progress.coerceIn(0, 100), selected.indeterminate)
        }
        return builder.build()
    }

    private fun defaultActions(context: Context): List<Notification.Action> =
        listOf(
            Notification.Action.Builder(null, "Rules", NotificationHudBinder.routeIntent(context, "/")).build(),
            Notification.Action.Builder(null, "Network", NotificationHudBinder.routeIntent(context, "/network")).build(),
            Notification.Action.Builder(null, "Ask", NotificationHudBinder.routeIntent(context, "/buddy/ask")).build(),
        )
}

class LockinNotificationDismissReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val source = intent?.getStringExtra("source") ?: return
        LockinNotificationHub.remove(context, source)
    }
}
