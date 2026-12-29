package dev.lockin.enforcer

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent

/** Local limit and weekly-review notifications. Nothing is uploaded. */
internal class LimitNotes(private val context: Context) : LimitNotesSink {
    override fun postLimit(flowId: String, thresholdMinutes: Int, title: String): Boolean {
        val text = "$thresholdMinutes minutes or less left on $title."
        val id = "limit:$flowId:$thresholdMinutes".hashCode()
        return post(LIMITS, "Limits", "limit:$flowId:$thresholdMinutes", id, "Limit close", text)
    }

    override fun postReview(): Boolean {
        return post(REVIEW, "Review", "review", REVIEW_ID, "Your week is ready.", "Open the weekly review.")
    }

    private fun post(
        channelId: String,
        channelName: String,
        source: String,
        id: Int,
        title: String,
        text: String,
    ): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        if (!manager.areNotificationsEnabled()) return false
        return try {
            val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)?.apply {
                putExtra(ROUTE_EXTRA, "/rules/review")
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            }
            val pending = launch?.let {
                PendingIntent.getActivity(
                    context,
                    id,
                    it,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            }
            LockinNotificationHub.post(
                context = context,
                source = source,
                title = title,
                detail = text,
                channelId = channelId,
                channelName = channelName,
                priority = 20,
                contentIntent = pending,
                smallIcon = android.R.drawable.ic_dialog_info,
            )
            NotificationTelemetryStore.requestRefresh(context)
            true
        } catch (_: SecurityException) {
            false
        }
    }

    companion object {
        const val ROUTE_EXTRA = "lockin_route"
        private const val LIMITS = "limits"
        private const val REVIEW = "review"
        private const val REVIEW_ID = 481
    }
}
