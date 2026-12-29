package dev.lockin.enforcer

import android.app.AppOpsManager
import android.app.usage.UsageEvents
import android.app.usage.UsageStatsManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.PowerManager
import android.os.Process

/** UsageStatsManager.queryEvents. Denied access yields no edges and does not throw. */
internal class UsageStatsSource(private val context: Context) : UsageEventsSource {
    override fun granted(): Boolean {
        val appOps = context.getSystemService(AppOpsManager::class.java) ?: return false
        val mode = appOps.unsafeCheckOpNoThrow(
            AppOpsManager.OPSTR_GET_USAGE_STATS,
            Process.myUid(),
            context.packageName,
        )
        return mode == AppOpsManager.MODE_ALLOWED
    }

    override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
        if (!granted() || fromInclusive >= toExclusive) return emptyList()
        val manager = context.getSystemService(UsageStatsManager::class.java) ?: return emptyList()
        val events = try {
            manager.queryEvents(fromInclusive, toExclusive)
        } catch (_: SecurityException) {
            null
        } ?: return emptyList()
        val out = ArrayList<UsageEdge>()
        val event = UsageEvents.Event()
        while (events.hasNextEvent()) {
            events.getNextEvent(event)
            when (event.eventType) {
                UsageEvents.Event.SCREEN_NON_INTERACTIVE,
                UsageEvents.Event.KEYGUARD_SHOWN,
                UsageEvents.Event.DEVICE_SHUTDOWN,
                -> {
                    out.add(
                        UsageEdge(
                            packageName = "",
                            atUnixMs = event.timeStamp,
                            resume = false,
                            kind = UsageEventKind.SCREEN_OFF,
                        ),
                    )
                }

                UsageEvents.Event.DEVICE_STARTUP -> {
                    out.add(
                        UsageEdge(
                            packageName = "",
                            atUnixMs = event.timeStamp,
                            resume = false,
                            kind = UsageEventKind.DEVICE_STARTUP,
                        ),
                    )
                }

                UsageEvents.Event.ACTIVITY_RESUMED -> {
                    val packageName = event.packageName ?: continue
                    out.add(
                        UsageEdge(
                            packageName = packageName,
                            atUnixMs = event.timeStamp,
                            resume = true,
                            kind = UsageEventKind.RESUME,
                            className = event.className.orEmpty(),
                        ),
                    )
                }

                UsageEvents.Event.ACTIVITY_PAUSED,
                UsageEvents.Event.ACTIVITY_STOPPED,
                -> {
                    val packageName = event.packageName ?: continue
                    out.add(
                        UsageEdge(
                            packageName = packageName,
                            atUnixMs = event.timeStamp,
                            resume = false,
                            kind = UsageEventKind.PAUSE,
                            className = event.className.orEmpty(),
                        ),
                    )
                }
            }
        }
        return out
    }

    companion object {
        fun homeLauncherPackages(context: Context): Set<String> {
            val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
            return try {
                val resolved = context.packageManager.queryIntentActivities(
                    intent,
                    PackageManager.ResolveInfoFlags.of(PackageManager.MATCH_DEFAULT_ONLY.toLong()),
                )
                resolved.mapNotNull { it.activityInfo?.packageName }.filter { it.isNotEmpty() }.toSet()
            } catch (_: Exception) {
                emptySet()
            }
        }

        fun isScreenInteractive(context: Context): Boolean {
            val pm = context.getSystemService(PowerManager::class.java) ?: return true
            return pm.isInteractive
        }
    }
}
