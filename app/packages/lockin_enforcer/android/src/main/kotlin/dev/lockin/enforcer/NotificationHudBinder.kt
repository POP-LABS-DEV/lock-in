package dev.lockin.enforcer

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.widget.RemoteViews

/** RemoteViews binders for the dense notification HUD. */
internal object NotificationHudBinder {
    private const val ROUTE_EXTRA = "lockin_route"

    data class Card(
        val source: String,
        val title: String,
        val detail: String,
        val progress: Int?,
        val indeterminate: Boolean,
    )

    fun bindCompact(
        context: Context,
        views: RemoteViews,
        telemetry: NotificationTelemetry,
        selected: Card,
        alarm: Boolean,
        alert: Card?,
    ) {
        setDot(views, R.id.lockin_notif_status_dot, if (alarm) NotificationTelemetry.Tone.Danger else telemetry.tone)
        when {
            alarm -> {
                views.setTextViewText(R.id.lockin_notif_compact_line1, selected.title)
                views.setTextViewText(R.id.lockin_notif_compact_line2, selected.detail)
            }
            alert != null -> {
                views.setTextViewText(R.id.lockin_notif_compact_line1, alert.title)
                views.setTextViewText(R.id.lockin_notif_compact_line2, alert.detail)
            }
            else -> {
                views.setTextViewText(R.id.lockin_notif_compact_line1, compactLine1(telemetry))
                views.setTextViewText(R.id.lockin_notif_compact_line2, compactLine2(telemetry))
            }
        }
        bindTimer(views, R.id.lockin_notif_compact_timer, telemetry)
        if (alarm) views.setViewVisibility(R.id.lockin_notif_compact_timer, android.view.View.GONE)
        views.setOnClickPendingIntent(R.id.lockin_notif_compact_line1, routeIntent(context, "/"))
    }

    fun bindPublicCompact(views: RemoteViews, telemetry: NotificationTelemetry) {
        setDot(views, R.id.lockin_notif_status_dot, telemetry.tone)
        views.setTextViewText(
            R.id.lockin_notif_compact_line1,
            "${telemetry.levelTitle} · ${NotificationFormat.publicNetworkLabel(telemetry.networkStatus)}",
        )
        views.setTextViewText(
            R.id.lockin_notif_compact_line2,
            "${telemetry.blocksToday} blocked · ${NotificationFormat.durationShort(telemetry.screenMsToday)} · " +
                "${telemetry.healthyGuards}/${NotificationTelemetry.GUARD_TOTAL} guards",
        )
        bindTimer(views, R.id.lockin_notif_compact_timer, telemetry, publicMode = true)
    }

    fun bindExpanded(
        context: Context,
        views: RemoteViews,
        telemetry: NotificationTelemetry,
        selected: Card,
        alarm: Boolean,
        alert: Card?,
        limit: Card?,
    ) {
        setDot(views, R.id.lockin_notif_status_dot, if (alarm) NotificationTelemetry.Tone.Danger else telemetry.tone)
        views.setTextViewText(R.id.lockin_notif_header_title, headerTitle(telemetry))
        bindTimer(views, R.id.lockin_notif_header_timer, telemetry)
        if (alarm) {
            views.setTextViewText(R.id.lockin_notif_header_title, selected.title)
            views.setViewVisibility(R.id.lockin_notif_header_timer, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_kpi_row, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_limit_row, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_schedule, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_guards_row, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_tail, android.view.View.GONE)
            views.setViewVisibility(R.id.lockin_notif_alarm_banner, android.view.View.VISIBLE)
            views.setTextViewText(R.id.lockin_notif_alarm_title, selected.title)
            views.setTextViewText(R.id.lockin_notif_alarm_detail, selected.detail)
            return
        }
        views.setViewVisibility(R.id.lockin_notif_alarm_banner, android.view.View.GONE)
        views.setOnClickPendingIntent(R.id.lockin_notif_header, routeIntent(context, "/"))
        views.setViewVisibility(R.id.lockin_notif_kpi_row, android.view.View.VISIBLE)
        views.setViewVisibility(R.id.lockin_notif_guards_row, android.view.View.VISIBLE)
        views.setTextViewText(R.id.lockin_notif_blocks_value, telemetry.blocksToday.toString())
        views.setTextViewText(
            R.id.lockin_notif_blocks_sub,
            "${telemetry.appBlocksToday} app · ${telemetry.webBlocksToday} web",
        )
        views.setTextViewText(
            R.id.lockin_notif_screen_value,
            NotificationFormat.durationShort(telemetry.screenMsToday),
        )
        views.setTextViewText(
            R.id.lockin_notif_screen_sub,
            NotificationFormat.screenDelta(telemetry.screenMsToday, telemetry.screenMsAvg7d),
        )
        views.setTextViewText(
            R.id.lockin_notif_net_value,
            NotificationFormat.netTraffic(telemetry.allowedBytes, telemetry.droppedBytes),
        )
        views.setTextViewText(R.id.lockin_notif_net_sub, "allow / drop")
        views.setTextViewText(
            R.id.lockin_notif_guard_value,
            "${telemetry.healthyGuards}/${NotificationTelemetry.GUARD_TOTAL}",
        )
        val tamper = if (telemetry.tampersToday > 0) "${telemetry.tampersToday} !" else "0 !"
        views.setTextViewText(R.id.lockin_notif_guard_sub, "${telemetry.rulesEnabled} rules · $tamper")
        views.setOnClickPendingIntent(R.id.lockin_notif_tile_blocks, routeIntent(context, "/rules/review"))
        views.setOnClickPendingIntent(R.id.lockin_notif_tile_screen, routeIntent(context, "/rules/review"))
        views.setOnClickPendingIntent(R.id.lockin_notif_tile_net, routeIntent(context, "/network"))
        views.setOnClickPendingIntent(R.id.lockin_notif_tile_protection, routeIntent(context, "/settings"))
        views.setOnClickPendingIntent(R.id.lockin_notif_guards_row, routeIntent(context, "/settings"))
        if (limit != null) {
            views.setViewVisibility(R.id.lockin_notif_limit_row, android.view.View.VISIBLE)
            views.setTextViewText(R.id.lockin_notif_limit_label, "${limit.title} · ${limit.detail}")
            val progress = limit.progress ?: 0
            views.setProgressBar(
                R.id.lockin_notif_limit_progress,
                100,
                progress.coerceIn(0, 100),
                limit.indeterminate || limit.progress == null,
            )
            views.setOnClickPendingIntent(R.id.lockin_notif_limit_row, routeIntent(context, "/rules/review"))
        } else {
            views.setViewVisibility(R.id.lockin_notif_limit_row, android.view.View.GONE)
        }
        when {
            telemetry.bedtimeMinute >= 0 -> {
                views.setViewVisibility(R.id.lockin_notif_schedule, android.view.View.VISIBLE)
                views.setTextViewText(
                    R.id.lockin_notif_schedule,
                    NotificationFormat.bedtimeLine(
                        telemetry.bedtimeMinute,
                        telemetry.bedtimeInMs,
                        telemetry.profileLabel,
                    ),
                )
            }
            telemetry.profileLabel.isNotBlank() -> {
                views.setViewVisibility(R.id.lockin_notif_schedule, android.view.View.VISIBLE)
                views.setTextViewText(R.id.lockin_notif_schedule, "Profile: ${telemetry.profileLabel}")
            }
            else -> views.setViewVisibility(R.id.lockin_notif_schedule, android.view.View.GONE)
        }
        bindGuards(context, views, telemetry)
        val tail = when {
            alert != null -> alert.detail.ifBlank { alert.title }
            telemetry.lastEvent.isNotBlank() -> {
                val age = if (telemetry.lastEventAtUnixMs > 0L) {
                    NotificationFormat.relativeAge(System.currentTimeMillis() - telemetry.lastEventAtUnixMs)
                } else {
                    ""
                }
                if (age.isEmpty()) telemetry.lastEvent else "${telemetry.lastEvent} · $age"
            }
            else -> ""
        }
        if (tail.isBlank()) {
            views.setViewVisibility(R.id.lockin_notif_tail, android.view.View.GONE)
        } else {
            views.setViewVisibility(R.id.lockin_notif_tail, android.view.View.VISIBLE)
            views.setTextViewText(R.id.lockin_notif_tail, tail)
        }
    }

    fun bindPublicExpanded(context: Context, views: RemoteViews, telemetry: NotificationTelemetry) {
        setDot(views, R.id.lockin_notif_status_dot, telemetry.tone)
        views.setTextViewText(
            R.id.lockin_notif_header_title,
            "${telemetry.levelTitle} · ${NotificationFormat.publicNetworkLabel(telemetry.networkStatus)}",
        )
        bindTimer(views, R.id.lockin_notif_header_timer, telemetry, publicMode = true)
        views.setTextViewText(R.id.lockin_notif_blocks_value, telemetry.blocksToday.toString())
        views.setTextViewText(
            R.id.lockin_notif_screen_value,
            NotificationFormat.durationShort(telemetry.screenMsToday),
        )
        views.setTextViewText(
            R.id.lockin_notif_net_value,
            NotificationFormat.netTraffic(telemetry.allowedBytes, telemetry.droppedBytes),
        )
        views.setTextViewText(
            R.id.lockin_notif_guard_value,
            "${telemetry.healthyGuards}/${NotificationTelemetry.GUARD_TOTAL}",
        )
        bindGuards(context, views, telemetry)
    }

    fun publicTitle(telemetry: NotificationTelemetry): String =
        "${telemetry.levelTitle} · ${NotificationFormat.publicNetworkLabel(telemetry.networkStatus)}"

    fun publicDetail(telemetry: NotificationTelemetry): String =
        "${telemetry.blocksToday} blocked · ${NotificationFormat.durationShort(telemetry.screenMsToday)} · " +
            "${telemetry.healthyGuards}/${NotificationTelemetry.GUARD_TOTAL} guards"

    fun routeIntent(context: Context, route: String): PendingIntent {
        val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)?.apply {
            putExtra(ROUTE_EXTRA, route)
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        } ?: Intent().setPackage(context.packageName)
        return PendingIntent.getActivity(
            context,
            route.hashCode(),
            launch,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun bindGuards(context: Context, views: RemoteViews, telemetry: NotificationTelemetry) {
        bindPill(context, views, R.id.lockin_notif_pill_vpn, !telemetry.vpnDown)
        bindPill(context, views, R.id.lockin_notif_pill_a11y, !telemetry.a11yDown)
        bindPill(context, views, R.id.lockin_notif_pill_vis, !telemetry.visDown)
        bindPill(context, views, R.id.lockin_notif_pill_ext, !telemetry.extDown)
        bindPill(context, views, R.id.lockin_notif_pill_notif, !telemetry.notifDown)
        bindPill(context, views, R.id.lockin_notif_pill_clk, !telemetry.clockDown)
    }

    private fun bindTimer(
        views: RemoteViews,
        viewId: Int,
        telemetry: NotificationTelemetry,
        publicMode: Boolean = false,
    ) {
        val now = System.currentTimeMillis()
        val passLeft = telemetry.passEndsAtUnixMs - now
        val lowerLeft = telemetry.loweringEligibleAtUnixMs - now
        views.setViewVisibility(viewId, android.view.View.VISIBLE)
        when {
            !publicMode && passLeft > 0L -> {
                views.setChronometerCountDown(viewId, true)
                views.setChronometer(viewId, SystemClock.elapsedRealtime() + passLeft, "PASS %s", true)
            }
            !publicMode && lowerLeft > 0L -> {
                views.setChronometerCountDown(viewId, true)
                views.setChronometer(viewId, SystemClock.elapsedRealtime() + lowerLeft, "LOWER %s", true)
            }
            else -> {
                views.setChronometerCountDown(viewId, false)
                views.setChronometer(viewId, telemetry.sessionStartedElapsedMs, "↑ %s", true)
            }
        }
    }

    private fun bindPill(context: Context, views: RemoteViews, viewId: Int, healthy: Boolean) {
        if (healthy) {
            views.setInt(viewId, "setBackgroundResource", R.drawable.lockin_notif_pill_ok)
            views.setTextColor(viewId, context.getColor(R.color.lockin_notif_ok))
        } else {
            views.setInt(viewId, "setBackgroundResource", R.drawable.lockin_notif_pill_danger)
            views.setTextColor(viewId, context.getColor(R.color.lockin_notif_danger))
        }
    }

    private fun setDot(views: RemoteViews, viewId: Int, tone: NotificationTelemetry.Tone) {
        val drawable = when (tone) {
            NotificationTelemetry.Tone.Ok -> R.drawable.lockin_notif_dot_ok
            NotificationTelemetry.Tone.Accent -> R.drawable.lockin_notif_dot_accent
            NotificationTelemetry.Tone.Danger -> R.drawable.lockin_notif_dot_danger
        }
        views.setImageViewResource(viewId, drawable)
    }

    private fun compactLine1(telemetry: NotificationTelemetry): String {
        val net = telemetry.upstreamLabel.ifBlank {
            NotificationFormat.publicNetworkLabel(telemetry.networkStatus)
        }
        val dns = if (telemetry.networkStatus.contains("DNS", ignoreCase = true)) " · DNS" else " · DNS OK"
        return "${telemetry.levelTitle} · $net$dns"
    }

    private fun compactLine2(telemetry: NotificationTelemetry): String {
        val bed = if (telemetry.bedtimeMinute >= 0) {
            " · Bed ${NotificationFormat.clockMinute(telemetry.bedtimeMinute)}"
        } else {
            ""
        }
        return "${telemetry.blocksToday} blocked · ${NotificationFormat.durationShort(telemetry.screenMsToday)} · " +
            "${telemetry.healthyGuards}/${NotificationTelemetry.GUARD_TOTAL} guards$bed"
    }

    private fun headerTitle(telemetry: NotificationTelemetry): String {
        val net = if (telemetry.upstreamLabel.isBlank()) {
            NotificationFormat.publicNetworkLabel(telemetry.networkStatus)
        } else {
            "${telemetry.upstreamLabel} · ${NotificationFormat.publicNetworkLabel(telemetry.networkStatus)}"
        }
        return "${telemetry.levelTitle} · $net"
    }
}
