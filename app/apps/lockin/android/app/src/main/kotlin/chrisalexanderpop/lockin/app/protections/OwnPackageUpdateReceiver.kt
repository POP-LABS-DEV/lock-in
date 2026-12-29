package chrisalexanderpop.lockin.app.protections

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.admin.DevicePolicyManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Process
import android.os.SystemClock
import android.util.Log
import chrisalexanderpop.lockin.app.wiring.VerticalWiring
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * Opens [OwnPackageUpdateWindow] so `just app install` / `adb install -r` can
 * replace Lock-In while freeze installs is on. Only shell, root, or this
 * package may open it.
 */
class OwnPackageUpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (action != actionFor(context.packageName)) return
        // Binder.getCallingUid() here is our own process, not the broadcaster.
        // Android enforces the manifest permission even for non-sharing senders.
        val callingUid = sentFromUid
        if (!uidAllowed(callingUid, Process.myUid(), intent.flags)) {
            Log.i(TAG, "own-update refused callingUid=$callingUid")
            return
        }
        val duration = intent.getLongExtra(EXTRA_DURATION_MS, OwnPackageUpdateWindow.DEFAULT_DURATION_MS)
        val app = context.applicationContext
        runUpdateWork {
            val manager = app.getSystemService(DevicePolicyManager::class.java) ?: return@runUpdateWork
            if (!manager.isDeviceOwnerApp(app.packageName)) return@runUpdateWork
            val admin = ComponentName(app.packageName, VerticalWiring.ADMIN_CLASS)
            openUpdateWindow(app, DevicePolicyManagerPort(manager, admin), duration)
        }
    }

    companion object {
        const val EXTRA_DURATION_MS = "duration_ms"

        fun actionFor(packageName: String): String = "$packageName.ALLOW_OWN_UPDATE"

        // `am broadcast` sets this system flag but need not opt into UID
        // sharing. Android strips the flag from every non-shell/non-root UID.
        private const val FLAG_RECEIVER_FROM_SHELL = 0x00400000

        internal fun uidAllowed(uid: Int, self: Int, flags: Int): Boolean =
            uid == Process.ROOT_UID || uid == Process.SHELL_UID || uid == self ||
                (uid == Process.INVALID_UID && flags and FLAG_RECEIVER_FROM_SHELL != 0)
    }
}

private const val TAG = "LockinOwnUpdate"

/** Explicit, unexported alarm target. A cold process always starts closed. */
class OwnPackageUpdateExpiry : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        runUpdateWork { restoreUpdateShields(app) }
    }
}

private fun BroadcastReceiver.runUpdateWork(work: () -> Unit) {
    val pending = goAsync()
    CoroutineScope(Dispatchers.IO).launch {
        try {
            work()
        } catch (error: Exception) {
            Log.w(TAG, "own-update operation failed", error)
        } finally {
            pending.finish()
        }
    }
}

internal fun openUpdateWindow(app: Context, port: DevicePolicyPort, durationMs: Long): OwnPackageUpdateWindow.Lease {
    check(!AppOverwriteGuard.isProtected(app)) { "App Overwrite Protection is ON" }
    return OwnPackageUpdateWindow.open(port, System.currentTimeMillis(), durationMs, SystemClock::elapsedRealtime) {
        scheduleExpiry(app, it)
    }
}

internal fun restoreUpdateShields(app: Context, cancel: OwnPackageUpdateWindow.Lease? = null) {
    OwnPackageUpdateWindow.restoreIfDue(System.currentTimeMillis(), cancel) {
        try {
            VerticalWiring.applyShields(app)
        } catch (error: Exception) {
            Log.w(TAG, "own-update restore failed; retrying", error)
            scheduleExpiry(app, SystemClock.elapsedRealtime() + 10_000L)
        }
    }
}

private fun scheduleExpiry(app: Context, deadline: Long) {
    val manager = checkNotNull(app.getSystemService(AlarmManager::class.java))
    val intent = Intent(app, OwnPackageUpdateExpiry::class.java)
        .setData(Uri.parse("lockin://own-update-expiry/$deadline"))
    val pending = PendingIntent.getBroadcast(app, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    // Never grant a window if its deadline cannot be armed. Distinct identities
    // keep a failed extension from replacing an earlier window's safety alarm.
    manager.setExactAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, deadline, pending)
}
