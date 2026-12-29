package chrisalexanderpop.lockin.app.protections

import android.app.admin.DevicePolicyManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.lockin.enforcer.clearStoredDecommission
import dev.lockin.enforcer.decommissionEligibleAt
import dev.lockin.enforcer.decommissionVerdict

/**
 * Fires a due removal at process start, and again while the process stays up.
 * The request call does not clear the owner. A phone that is not the owner
 * drops a stale record and does not open setup.
 */
object DecommissionWatch {
    private val handler = Handler(Looper.getMainLooper())
    private var wait: Runnable? = null

    fun arm(context: Context) {
        val app = context.applicationContext
        handler.post { check(app) }
    }

    fun check(context: Context) {
        wait?.let(handler::removeCallbacks)
        wait = null
        val now = System.currentTimeMillis()
        val verdict = try {
            decommissionVerdict(context, now)
        } catch (error: Exception) {
            Log.i(TAG, "decommission ${error.javaClass.simpleName}")
            return
        }
        when (verdict) {
            "fire" -> fire(context)
            "waiting" -> schedule(context, now)
        }
    }

    private fun schedule(context: Context, now: Long) {
        val eligible = try {
            decommissionEligibleAt(context)
        } catch (error: Exception) {
            Log.i(TAG, "decommission wait ${error.javaClass.simpleName}")
            return
        }
        val raw = eligible - now
        val delay = if (raw > 0) raw.coerceAtMost(DAY_MS) else MINUTE_MS
        val app = context.applicationContext
        val next = Runnable { check(app) }
        wait = next
        handler.postDelayed(next, delay)
    }

    private fun fire(context: Context) {
        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        settleDecommission(
            fire = true,
            isDeviceOwner = manager.isDeviceOwnerApp(context.packageName),
            packageName = context.packageName,
            owner = DeviceOwnerClear(manager),
            clearPending = {
                try {
                    clearStoredDecommission(context)
                } catch (error: Exception) {
                    Log.i(TAG, "decommission clear ${error.javaClass.simpleName}")
                }
            },
            startSetup = {},
        )
    }

    private const val TAG = "LockinDecommission"
    private const val MINUTE_MS = 60_000L
    private const val DAY_MS = 24 * MINUTE_MS * 60
}
